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
    if node.kind() != "using_directive" {
        return Ok(None);
    }
    let range = node_range(node)?;
    let mut cursor = node.walk();
    let name = node
        .named_children(&mut cursor)
        .filter(|child| !child.is_extra())
        .last()
        .ok_or(ExtractionError::MalformedDependency { range })?;
    let dependency = RawDependency::new(
        node_text(name, source)?.to_owned(),
        DependencyKind::Import,
        node_range(name)?,
    );
    Ok(Some(vec![dependency]))
}
