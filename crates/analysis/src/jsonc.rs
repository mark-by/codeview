use codeview_model::DependencyKind;
use tree_sitter::{Node, Parser};

use super::{AnalysisInput, output::Extraction, syntax::text_range};

/// Имена корневых и именованных конфигураций TypeScript и JavaScript.
pub fn is_ecma_config_name(name: &str) -> bool {
    name.strip_suffix(".json").is_some_and(|stem| {
        matches!(stem, "tsconfig" | "jsconfig")
            || stem.split_once('.').is_some_and(|(prefix, suffix)| {
                matches!(prefix, "tsconfig" | "jsconfig") && !suffix.is_empty()
            })
    })
}

pub(super) fn with_object<T>(
    parser: &mut Parser,
    text: &str,
    read: impl FnOnce(Node<'_>, &str) -> T,
) -> Option<T> {
    let input = format!("({text}\n)");
    let tree = parser.parse(&input, None)?;
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    let mut cursor = root.walk();
    let statement = root
        .named_children(&mut cursor)
        .find(|node| !node.is_extra())?;
    let expression = statement.named_child(0)?;
    let object = expression.named_child(0)?;
    (expression.kind() == "parenthesized_expression"
        && object.kind() == "object"
        && statement.end_byte() == input.len())
    .then(|| read(object, &input))
}

pub(super) fn extract(parser: &mut Parser, input: &AnalysisInput) -> Extraction {
    let mut result = Extraction::default();
    with_object(parser, input.source(), |object, text| {
        let Some(references) = property(object, text, "references").filter(|n| n.kind() == "array")
        else {
            return;
        };
        let mut cursor = references.walk();
        for project in references.named_children(&mut cursor) {
            if let Some((value, specifier)) = property(project, text, "path")
                .and_then(|value| Some((value, string(value, text)?)))
            {
                // Начальная скобка обёртки компенсирует открывающую кавычку.
                result.push_dependency(
                    input,
                    (
                        specifier,
                        DependencyKind::Reference,
                        text_range(value.start_byte(), value.end_byte().saturating_sub(2)),
                    ),
                );
            }
        }
    });
    result
}

pub(super) fn property<'a>(node: Node<'a>, text: &str, name: &str) -> Option<Node<'a>> {
    pairs(node, text)
        .rfind(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

pub(super) fn pairs<'tree, 'text>(
    node: Node<'tree>,
    text: &'text str,
) -> impl DoubleEndedIterator<Item = (&'text str, Node<'tree>)> {
    (0..node.named_child_count()).filter_map(move |index| {
        if node.kind() != "object" {
            return None;
        }
        let pair = node.named_child(index)?;
        let key = string(pair.child_by_field_name("key")?, text)?;
        Some((key, pair.child_by_field_name("value")?))
    })
}

pub(super) fn string<'a>(node: Node<'_>, text: &'a str) -> Option<&'a str> {
    if node.kind() != "string" {
        return None;
    }
    let text = text
        .get(node.byte_range())?
        .strip_prefix('"')?
        .strip_suffix('"')?;
    (!text.contains('\\')).then_some(text)
}
