use codeview_model::DependencyKind;
use tree_sitter::Node;

use crate::pipeline::{
    ExtractionError,
    extract::RawDependency,
    syntax::{node_range, node_text},
};

pub(super) fn dependencies(
    node: Node<'_>,
    source: &str,
) -> Result<Option<Vec<RawDependency>>, ExtractionError> {
    match node.kind() {
        "import_statement" => Ok(Some(import_list(node, source)?)),
        "import_from_statement" => Ok(Some(vec![from_module(node, source)?])),
        _ => Ok(None),
    }
}

fn import_list(node: Node<'_>, source: &str) -> Result<Vec<RawDependency>, ExtractionError> {
    let mut dependencies = Vec::new();
    let mut cursor = node.walk();
    for imported in node.children_by_field_name("name", &mut cursor) {
        dependencies.push(raw_dependency(import_name(imported)?, source)?);
    }
    Ok(dependencies)
}

fn from_module(node: Node<'_>, source: &str) -> Result<RawDependency, ExtractionError> {
    let module =
        node.child_by_field_name("module_name")
            .ok_or(ExtractionError::MalformedDependency {
                range: node_range(node)?,
            })?;
    let mut dependency = raw_dependency(module, source)?;
    let mut cursor = node.walk();
    for imported in node.children_by_field_name("name", &mut cursor) {
        dependency
            .python_members
            .push(node_text(import_name(imported)?, source)?.to_owned());
    }
    Ok(dependency)
}

fn import_name(imported: Node<'_>) -> Result<Node<'_>, ExtractionError> {
    if imported.kind() == "aliased_import" {
        imported
            .child_by_field_name("name")
            .ok_or(ExtractionError::MalformedDependency {
                range: node_range(imported)?,
            })
    } else {
        Ok(imported)
    }
}

fn raw_dependency(node: Node<'_>, source: &str) -> Result<RawDependency, ExtractionError> {
    Ok(RawDependency::new(
        node_text(node, source)?.to_owned(),
        DependencyKind::Import,
        node_range(node)?,
    ))
}
