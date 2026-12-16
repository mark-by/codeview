use std::collections::{BTreeMap, BTreeSet};

use codeview_model::DependencyKind;
use tree_sitter::Node;

use crate::pipeline::{
    ExtractionError,
    extract::RawDependency,
    syntax::{node_range, node_text, quoted_text},
};

#[derive(Default)]
pub(super) struct Bindings {
    imports: BTreeMap<String, String>,
    rendered: BTreeSet<String>,
}

impl Bindings {
    pub(super) fn collect(root: Node<'_>, source: &str, errors: &mut Vec<ExtractionError>) -> Self {
        let mut bindings = Self::default();
        let mut cursor = root.walk();
        for node in root.named_children(&mut cursor) {
            if let Err(error) = bindings.collect_import(node, source) {
                errors.push(error);
            }
        }
        bindings
    }

    fn collect_import(&mut self, node: Node<'_>, source: &str) -> Result<(), ExtractionError> {
        if node.kind() != "import_statement" || has_type_modifier(node) {
            return Ok(());
        }
        let (Some(module), Some(clause)) = (
            node.child_by_field_name("source"),
            named_child(node, "import_clause"),
        ) else {
            return Ok(());
        };
        let (specifier, _) = quoted_text(module, source)?;
        let mut insert = |name| -> Result<(), ExtractionError> {
            if let Some(name) = name {
                self.imports
                    .insert(node_text(name, source)?.to_owned(), specifier.clone());
            }
            Ok(())
        };
        let mut cursor = clause.walk();
        for part in clause.named_children(&mut cursor) {
            if part.kind() == "named_imports" {
                let mut cursor = part.walk();
                for item in part.named_children(&mut cursor) {
                    if !has_type_modifier(item) {
                        let name = item
                            .child_by_field_name("alias")
                            .or_else(|| item.child_by_field_name("name"));
                        insert(name)?;
                    }
                }
            } else {
                let name = match part.kind() {
                    "identifier" => Some(part),
                    "namespace_import" => named_child(part, "identifier"),
                    _ => None,
                };
                insert(name)?;
            }
        }
        Ok(())
    }

    pub(super) fn render(
        &mut self,
        node: Node<'_>,
        source: &str,
    ) -> Result<Option<RawDependency>, ExtractionError> {
        if self.imports.is_empty()
            || !matches!(
                node.kind(),
                "jsx_opening_element" | "jsx_self_closing_element"
            )
        {
            return Ok(None);
        }
        let Some(name) = node.child_by_field_name("name") else {
            return Ok(None);
        };
        let tag = node_text(name, source)?;
        let binding = match name.kind() {
            "identifier" if !tag.starts_with(|c: char| c.is_ascii_lowercase()) => tag,
            "member_expression" => node_text(member_root(name), source)?,
            _ => return Ok(None),
        };
        let Some(specifier) = self.imports.get(binding) else {
            return Ok(None);
        };
        let key = if name.kind() == "member_expression" {
            tag.chars().filter(|c| !c.is_whitespace()).collect()
        } else {
            tag.to_owned()
        };
        if !self.rendered.insert(key) {
            return Ok(None);
        }
        Ok(Some(RawDependency::new(
            specifier.clone(),
            DependencyKind::Reference,
            node_range(name)?,
        )))
    }
}

fn member_root(mut node: Node<'_>) -> Node<'_> {
    while let Some(object) = node.child_by_field_name("object") {
        node = object;
    }
    node
}

fn has_type_modifier(node: Node<'_>) -> bool {
    let mut cursor = node.walk();
    let mut children = node.children(&mut cursor);
    children.any(|child| child.kind() == "type")
}

fn named_child<'tree>(node: Node<'tree>, kind: &str) -> Option<Node<'tree>> {
    let mut cursor = node.walk();
    let mut children = node.named_children(&mut cursor);
    children.find(|child| child.kind() == kind)
}
