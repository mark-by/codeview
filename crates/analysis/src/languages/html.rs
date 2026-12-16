use codeview_model::DependencyKind;
use tree_sitter::Node;

use crate::pipeline::{ExtractionError, extract::RawDependency, syntax::node_range};

pub(super) fn dependencies(
    node: Node<'_>,
    source: &str,
) -> Result<Option<Vec<RawDependency>>, ExtractionError> {
    let Some(value) = script_source(node, source) else {
        return Ok(None);
    };
    let Some(path) = crate::pipeline::syntax::url_path(source[value.byte_range()].trim()) else {
        return Ok(None);
    };
    Ok(Some(vec![RawDependency::new(
        path.to_owned(),
        DependencyKind::Import,
        node_range(value)?,
    )]))
}

fn script_source<'tree>(node: Node<'tree>, source: &str) -> Option<Node<'tree>> {
    if node.kind() != "script_element" {
        return None;
    }
    let tag = node.named_child(0)?;
    if tag.kind() != "start_tag" || tag.has_error() {
        return None;
    }
    let mut cursor = tag.walk();
    let mut src = None;
    let mut script_type = None;
    for attribute in tag
        .named_children(&mut cursor)
        .filter(|n| n.kind() == "attribute")
    {
        let name = &source[attribute.named_child(0)?.byte_range()];
        let value = attribute
            .named_child(1)
            .and_then(|value| match value.kind() {
                "attribute_value" => Some(value),
                "quoted_attribute_value" => value.named_child(0),
                _ => None,
            });
        if name.eq_ignore_ascii_case("src") {
            src.get_or_insert(value);
        } else if name.eq_ignore_ascii_case("type") {
            script_type.get_or_insert_with(|| value.map_or("", |n| source[n.byte_range()].trim()));
        }
    }
    let kind = script_type.unwrap_or("");
    (kind.is_empty()
        || ["module", "text/javascript", "application/javascript"]
            .iter()
            .any(|candidate| kind.eq_ignore_ascii_case(candidate)))
    .then_some(src.flatten())
    .flatten()
}
