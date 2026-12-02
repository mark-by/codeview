use codeview_model::DependencyKind;
use tree_sitter::Node;

use crate::{
    ExtractionError,
    extract::RawDependency,
    syntax::{node_range, node_text},
};

pub(super) fn dependencies(
    node: Node<'_>,
    source: &str,
) -> Result<Option<Vec<RawDependency>>, ExtractionError> {
    match node.kind() {
        "use_declaration" => {
            let mut tree = UseTree {
                source,
                imports: Vec::new(),
            };
            tree.visit(required(node, "argument")?, "")?;
            Ok(Some(tree.imports))
        }
        "mod_item" if node.child_by_field_name("body").is_none() => {
            let name = required(node, "name")?;
            Ok(Some(vec![RawDependency::new(
                node_text(name, source)?.to_owned(),
                DependencyKind::Module,
                node_range(name)?,
            )]))
        }
        _ => Ok(None),
    }
}

fn required<'a>(node: Node<'a>, field: &str) -> Result<Node<'a>, ExtractionError> {
    if let Some(child) = node.child_by_field_name(field) {
        return Ok(child);
    }
    Err(ExtractionError::MalformedDependency {
        range: node_range(node)?,
    })
}

struct UseTree<'a> {
    source: &'a str,
    imports: Vec<RawDependency>,
}

impl UseTree<'_> {
    fn visit(&mut self, node: Node<'_>, prefix: &str) -> Result<(), ExtractionError> {
        match node.kind() {
            "use_list" => self.visit_list(node, prefix),
            "scoped_use_list" => self.visit_scope(node, prefix),
            "use_as_clause" => self.visit(required(node, "path")?, prefix),
            _ => self.visit_leaf(node, prefix),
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

    fn visit_leaf(&mut self, node: Node<'_>, prefix: &str) -> Result<(), ExtractionError> {
        let spelling = node_text(node, self.source)?;
        let leaf = if spelling == "self" && !prefix.is_empty() {
            ""
        } else {
            spelling
        };
        self.imports.push(RawDependency::new(
            combine(prefix, leaf),
            DependencyKind::Import,
            node_range(node)?,
        ));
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
