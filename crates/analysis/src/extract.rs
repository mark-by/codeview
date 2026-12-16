use std::collections::BTreeSet;

use codeview_model::{DependencyKind, DependencyRecord, FileId, SymbolId, TextRange};
use tree_sitter::Node;

use super::{
    AnalysisInput, ExtractionError, Language, SymbolBlock, SymbolKind, SymbolOutline, languages,
    output::Extraction, syntax::node_range,
};

pub(super) struct RawDependency {
    pub(crate) specifier: String,
    pub(crate) kind: DependencyKind,
    pub(crate) range: TextRange,
    pub(crate) python_members: Vec<String>,
    pub(crate) rust_import: Option<String>,
    pub(crate) rust_export: Option<String>,
    pub(crate) exact_path: bool,
}

impl RawDependency {
    pub(crate) const fn new(specifier: String, kind: DependencyKind, range: TextRange) -> Self {
        Self {
            specifier,
            kind,
            range,
            python_members: Vec::new(),
            rust_import: None,
            rust_export: None,
            exact_path: false,
        }
    }
}

struct ExtractContext<'a> {
    language: Language,
    source: &'a str,
    file: &'a FileId,
}

#[derive(Default)]
struct ExtractionState {
    parents: Vec<String>,
    result: Extraction,
    jsx: tsx::Bindings,
    rust_types: BTreeSet<String>,
}

#[derive(Clone, Copy)]
struct SymbolDeclaration<'a> {
    node: Node<'a>,
    kind: SymbolKind,
}

pub(super) fn extract(input: &AnalysisInput, root: Node<'_>) -> Extraction {
    if input.language() == Language::Shell {
        return shell::extract(input, root);
    }
    let context = ExtractContext {
        language: input.language(),
        source: input.source(),
        file: input.file(),
    };
    let mut state = ExtractionState::default();
    if context.language == Language::Tsx {
        state.jsx = tsx::Bindings::collect(root, context.source, &mut state.result.errors);
    }
    visit(&context, root, &mut state);
    state.result
}

fn visit(context: &ExtractContext<'_>, node: Node<'_>, state: &mut ExtractionState) {
    collect_syntax_error(node, &mut state.result.errors);
    context.collect_dependencies(node, state);
    match state.jsx.render(node, context.source) {
        Ok(Some(fact)) => {
            state.result.dependencies.push(
                DependencyRecord::new(context.file.clone(), fact.specifier, fact.range)
                    .with_kind(fact.kind),
            );
        }
        Ok(None) => {}
        Err(error) => state.result.errors.push(error),
    }
    if context.language == Language::Rust {
        languages::rust::collect_items(node, context.source, &mut state.result.rust_surface);
        if node.kind() == "impl_item" {
            match SymbolBlock::rust_impl(node) {
                Ok(Some(block)) => state.result.symbol_blocks.push(block),
                Ok(None) => {}
                Err(error) => state.result.errors.push(error),
            }
        }
    }

    if let Some(kind) = languages::symbol_kind(context.language, node.kind()) {
        let declaration = SymbolDeclaration { node, kind };
        match context.build_symbol(declaration, &state.parents) {
            Ok((symbol, name, block)) => {
                state.result.symbols.push(symbol);
                state.result.symbol_blocks.push(block);
                let depth = state.parents.len();
                state.parents.push(name);
                visit_children(context, node, state);
                if node.kind() != "file_scoped_namespace_declaration" {
                    state.parents.truncate(depth);
                }
                return;
            }
            Err(error) => state.result.errors.push(error),
        }
    }
    visit_children(context, node, state);
}

fn collect_syntax_error(node: Node<'_>, errors: &mut Vec<ExtractionError>) {
    if !node.is_error() && !node.is_missing() {
        return;
    }
    match node_range(node) {
        Ok(range) => errors.push(ExtractionError::Syntax { range }),
        Err(error) => errors.push(error),
    }
}

impl ExtractContext<'_> {
    fn collect_dependencies(&self, node: Node<'_>, state: &mut ExtractionState) {
        match languages::dependencies(self.language, node, self.source) {
            Ok(Some(dependencies)) => {
                for dependency in dependencies {
                    if self.language == Language::Rust
                        && node.kind() == "type_identifier"
                        && !state.rust_types.insert(dependency.specifier.clone())
                    {
                        continue;
                    }
                    if let Some(name) = dependency.rust_import {
                        state
                            .result
                            .rust_surface
                            .imports
                            .push((name, dependency.specifier.clone()));
                    }
                    if let Some(name) = dependency.rust_export {
                        state
                            .result
                            .rust_surface
                            .exports
                            .push((name, dependency.specifier.clone()));
                    }
                    if !dependency.python_members.is_empty() {
                        state
                            .result
                            .python_members
                            .insert(dependency.range, dependency.python_members);
                    }
                    if dependency.exact_path {
                        state.result.exact_paths.insert(dependency.range);
                    }
                    state.result.dependencies.push(
                        DependencyRecord::new(
                            self.file.clone(),
                            dependency.specifier,
                            dependency.range,
                        )
                        .with_kind(dependency.kind),
                    );
                }
            }
            Ok(None) => {}
            Err(error) => state.result.errors.push(error),
        }
    }

    fn build_symbol(
        &self,
        declaration: SymbolDeclaration<'_>,
        parents: &[String],
    ) -> Result<(SymbolOutline, String, SymbolBlock), ExtractionError> {
        let node = declaration.node;
        let range = node_range(node)?;
        let name_node = node
            .child_by_field_name("name")
            .ok_or(ExtractionError::MissingSymbolName { range })?;
        let name = super::syntax::node_text(name_node, self.source)?;
        if name.is_empty() {
            return Err(ExtractionError::MissingSymbolName { range });
        }
        let mut path = parents.to_vec();
        path.push(name.to_owned());
        let id = SymbolId::new(self.file.clone(), path)?;
        let kind = if self.language == Language::Rust
            && declaration.kind == SymbolKind::Function
            && node
                .parent()
                .and_then(|list| list.parent())
                .is_some_and(|owner| matches!(owner.kind(), "impl_item" | "trait_item"))
        {
            SymbolKind::Method
        } else {
            declaration.kind
        };
        let name_range = node_range(name_node)?;
        let body_range = callable_body(node, kind)?;
        Ok((
            SymbolOutline::new(id, declaration.kind, range),
            name.to_owned(),
            SymbolBlock::new((range, name_range), kind, body_range),
        ))
    }
}

fn callable_body(node: Node<'_>, kind: SymbolKind) -> Result<Option<TextRange>, ExtractionError> {
    if !kind.is_callable() {
        return Ok(None);
    }
    node.child_by_field_name("body")
        .filter(|body| !body.is_missing() && body.start_byte() < body.end_byte())
        .map(node_range)
        .transpose()
}

fn visit_children(context: &ExtractContext<'_>, node: Node<'_>, state: &mut ExtractionState) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        visit(context, child, state);
    }
}
mod shell;
mod tsx;
