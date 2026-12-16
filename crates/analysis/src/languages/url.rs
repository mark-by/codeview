use codeview_model::DependencyKind;
use tree_sitter::Node;

use crate::pipeline::{
    ExtractionError,
    extract::RawDependency,
    syntax::{text_range, url_path},
};

pub(super) fn dependency(
    node: Node<'_>,
    source: &str,
) -> Result<Option<RawDependency>, ExtractionError> {
    let Some(literal) = file_url(node, source) else {
        return Ok(None);
    };
    let text = &source[literal.byte_range()];
    let Some((inner, delimiter)) = text
        .get(1..text.len().saturating_sub(1))
        .zip(text.as_bytes().first())
    else {
        return Ok(None);
    };
    if inner.contains('\\') || (*delimiter == b'`' && inner.contains("${")) {
        return Ok(None);
    }
    let Some(path) = url_path(inner).filter(|path| !path.starts_with('/')) else {
        return Ok(None);
    };
    let mut dependency = RawDependency::new(
        path.to_owned(),
        DependencyKind::Reference,
        text_range(
            literal.start_byte().saturating_add(1),
            literal.end_byte().saturating_sub(1),
        )?,
    );
    dependency.exact_path = true;
    Ok(Some(dependency))
}

fn file_url<'tree>(node: Node<'tree>, source: &str) -> Option<Node<'tree>> {
    let constructor = node.child_by_field_name("constructor")?;
    if node.has_error()
        || constructor.kind() != "identifier"
        || &source[constructor.byte_range()] != "URL"
    {
        return None;
    }
    let arguments = node.child_by_field_name("arguments")?;
    let mut cursor = arguments.walk();
    let mut args = arguments
        .named_children(&mut cursor)
        .filter(|arg| !arg.is_extra());
    let literal = args.next()?;
    let base = args.next()?;
    if args.next().is_some() || !matches!(literal.kind(), "string" | "template_string") {
        return None;
    }
    let object = base.child_by_field_name("object")?;
    let property = base.child_by_field_name("property")?;
    (base.kind() == "member_expression"
        && base.child_by_field_name("optional_chain").is_none()
        && object.kind() == "meta_property"
        && object
            .child(0)
            .is_some_and(|child| child.kind() == "import")
        && &source[property.byte_range()] == "url")
        .then_some(literal)
}
