use codeview_model::DependencyKind;
use tree_sitter::Node;

use crate::pipeline::{
    ExtractionError,
    extract::RawDependency,
    syntax::{node_range, node_text},
};

use super::required;

pub(super) fn dependencies(
    node: Node<'_>,
    source: &str,
    public: bool,
) -> Result<Vec<RawDependency>, ExtractionError> {
    let mut tree = UseTree {
        source,
        imports: Vec::new(),
        public,
    };
    tree.visit(required(node, "argument")?, "")?;
    Ok(tree.imports)
}

struct UseTree<'a> {
    source: &'a str,
    imports: Vec<RawDependency>,
    public: bool,
}

impl UseTree<'_> {
    fn visit(&mut self, node: Node<'_>, prefix: &str) -> Result<(), ExtractionError> {
        match node.kind() {
            "use_list" => self.visit_list(node, prefix),
            "scoped_use_list" => self.visit_scope(node, prefix),
            "use_as_clause" => self.visit_leaf(
                required(node, "path")?,
                (
                    prefix,
                    Some(node_text(required(node, "alias")?, self.source)?),
                ),
            ),
            _ => self.visit_leaf(node, (prefix, None)),
        }
    }

    fn visit_list(&mut self, node: Node<'_>, prefix: &str) -> Result<(), ExtractionError> {
        let mut cursor = node.walk();
        for child in node
            .named_children(&mut cursor)
            .filter(|child| !child.is_extra())
        {
            self.visit(child, prefix)?;
        }
        Ok(())
    }

    fn visit_scope(&mut self, node: Node<'_>, prefix: &str) -> Result<(), ExtractionError> {
        let scope = node
            .child_by_field_name("path")
            .map(|path| node_text(path, self.source))
            .transpose()?
            .unwrap_or("");
        self.visit(required(node, "list")?, &combine(prefix, scope))
    }

    fn visit_leaf(
        &mut self,
        node: Node<'_>,
        (prefix, alias): (&str, Option<&str>),
    ) -> Result<(), ExtractionError> {
        let spelling = node_text(node, self.source)?;
        let leaf = if spelling == "self" && !prefix.is_empty() {
            ""
        } else {
            spelling
        };
        let specifier = combine(prefix, leaf);
        let mut dependency =
            RawDependency::new(specifier, DependencyKind::Import, node_range(node)?);
        let name = alias.unwrap_or_else(|| {
            dependency
                .specifier
                .rsplit("::")
                .next()
                .unwrap_or("")
                .trim()
        });
        if !matches!(name, "" | "_") {
            dependency.rust_import = Some(name.trim_start_matches("r#").into());
        }
        if self.public && !matches!(name, "" | "_") {
            dependency.rust_export = Some(name.trim_start_matches("r#").into());
        }
        self.imports.push(dependency);
        Ok(())
    }
}

fn combine(prefix: &str, leaf: &str) -> String {
    if prefix.is_empty() {
        leaf.to_owned()
    } else if leaf.is_empty() {
        prefix.to_owned()
    } else {
        format!("{prefix}::{leaf}")
    }
}
