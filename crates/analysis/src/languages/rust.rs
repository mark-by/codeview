use codeview_model::{DependencyKind, TextRange};
use tree_sitter::Node;

use crate::pipeline::{
    ExtractionError, SymbolBlock, SymbolKind,
    extract::RawDependency,
    syntax::{node_range, node_text},
};

impl SymbolBlock {
    pub(crate) fn rust_impl(node: Node<'_>) -> Result<Option<Self>, ExtractionError> {
        let Some(target) = impl_type_name(node) else {
            return Ok(None);
        };
        let range = node_range(node)?;
        let name_range = node_range(target)?;
        Ok(Some(Self::new((range, name_range), SymbolKind::Type, None)))
    }
}

fn impl_type_name(node: Node<'_>) -> Option<Node<'_>> {
    let mut target = node.child_by_field_name("type")?;
    loop {
        let field = match target.kind() {
            "generic_type" | "reference_type" | "pointer_type" => "type",
            "scoped_type_identifier" => "name",
            "type_identifier" | "primitive_type" if !target.is_missing() => return Some(target),
            _ => return None,
        };
        target = target.child_by_field_name(field)?;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Item {
    Module,
    Associated,
    Value,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in super::super) struct Surface {
    pub(crate) items: BTreeMap<String, (Item, bool)>,
    pub(crate) ranges: BTreeMap<String, TextRange>,
    pub(crate) imports: Vec<(String, String)>,
    pub(crate) exports: Vec<(String, String)>,
}

pub(in super::super) fn collect_items(node: Node<'_>, source: &str, surface: &mut Surface) {
    if !file_item(node) {
        return;
    }
    let kind = match node.kind() {
        "mod_item" if node.child_by_field_name("body").is_none() => Item::Module,
        "struct_item" | "enum_item" | "union_item" | "type_item" | "trait_item" => Item::Associated,
        "function_item" | "const_item" | "static_item" | "macro_definition" => Item::Value,
        _ => return,
    };
    if let Some(name) = node.child_by_field_name("name")
        && let Ok(name) = node_text(name, source)
        && let Ok(range) = node_range(node)
    {
        let name = name.trim_start_matches("r#");
        surface
            .items
            .insert(name.into(), (kind, is_public(node, source)));
        surface.ranges.insert(name.into(), range);
    }
}

fn file_item(node: Node<'_>) -> bool {
    node.parent()
        .is_some_and(|parent| parent.kind() == "source_file")
}

fn is_public(node: Node<'_>, source: &str) -> bool {
    node.named_child(0)
        .filter(|child| child.kind() == "visibility_modifier")
        .is_some_and(|visibility| node_text(visibility, source).is_ok_and(|text| text == "pub"))
}

pub(super) fn dependencies(
    node: Node<'_>,
    source: &str,
) -> Result<Option<Vec<RawDependency>>, ExtractionError> {
    match node.kind() {
        "use_declaration" => Ok(Some(use_tree::dependencies(
            node,
            source,
            file_item(node) && is_public(node, source),
        )?)),
        "macro_invocation" => include::dependency(node, source),
        "type_identifier" if is_unqualified_type(node) => Ok(Some(vec![RawDependency::new(
            node_text(node, source)?.trim_start_matches("r#").to_owned(),
            DependencyKind::Reference,
            node_range(node)?,
        )])),
        "scoped_identifier" | "scoped_type_identifier" if is_reference(node) => {
            let mut parts = Vec::new();
            if !path_segments(node, source, &mut parts)? {
                return Ok(None);
            }
            Ok(Some(vec![RawDependency::new(
                parts.join("::"),
                DependencyKind::Reference,
                node_range(node)?,
            )]))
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

fn is_unqualified_type(node: Node<'_>) -> bool {
    if node.parent().is_some_and(|parent| {
        parent.kind() == "scoped_type_identifier"
            || (parent.child_by_field_name("name") == Some(node)
                && matches!(
                    parent.kind(),
                    "struct_item"
                        | "enum_item"
                        | "union_item"
                        | "trait_item"
                        | "type_item"
                        | "type_parameter"
                ))
    }) {
        return false;
    }
    !in_excluded_syntax(node)
}

fn in_excluded_syntax(mut node: Node<'_>) -> bool {
    while let Some(parent) = node.parent() {
        if matches!(
            parent.kind(),
            "use_declaration" | "attribute_item" | "inner_attribute_item"
        ) {
            return true;
        }
        node = parent;
    }
    false
}

fn is_reference(mut node: Node<'_>) -> bool {
    if node.parent().is_some_and(|parent| {
        parent.child_by_field_name("path") == Some(node)
            || (parent.kind() == "generic_type"
                && parent
                    .parent()
                    .is_some_and(|outer| outer.child_by_field_name("path") == Some(parent)))
    }) {
        return false;
    }
    while let Some(parent) = node.parent() {
        match parent.kind() {
            "use_declaration" | "attribute_item" | "inner_attribute_item" => return false,
            "scoped_identifier"
            | "scoped_type_identifier"
            | "generic_type"
            | "use_list"
            | "use_as_clause"
            | "use_wildcard"
            | "scoped_use_list" => node = parent,
            _ => break,
        }
    }
    true
}

fn path_segments<'a>(
    node: Node<'_>,
    source: &'a str,
    parts: &mut Vec<&'a str>,
) -> Result<bool, ExtractionError> {
    match node.kind() {
        "scoped_identifier" | "scoped_type_identifier" => {
            if let Some(prefix) = node.child_by_field_name("path") {
                if !path_segments(prefix, source, parts)? {
                    return Ok(false);
                }
            } else {
                parts.push("");
            }
            path_segments(required(node, "name")?, source, parts)
        }
        "generic_type" => path_segments(required(node, "type")?, source, parts),
        "identifier" | "type_identifier" | "crate" | "self" | "super" => {
            parts.push(node_text(node, source)?.trim_start_matches("r#"));
            Ok(true)
        }
        _ => Ok(false),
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

mod include;
mod use_tree;

use std::collections::BTreeMap;
