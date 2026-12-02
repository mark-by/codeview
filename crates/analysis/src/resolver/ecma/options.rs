use std::collections::BTreeMap;

use tree_sitter::{Node, Parser};

use crate::Language;

#[derive(Debug, Default)]
pub(in crate::resolver) struct EcmaConfig {
    pub(super) base_url: Option<String>,
    paths: BTreeMap<String, Vec<String>>,
}

impl EcmaConfig {
    pub(in crate::resolver) fn parse(text: &str) -> Self {
        parse(text).unwrap_or_default()
    }

    pub(super) fn alias<'a>(&self, specifier: &'a str) -> Option<(&[String], &'a str)> {
        if let Some(targets) = self.paths.get(specifier) {
            return Some((targets, ""));
        }
        self.paths
            .iter()
            .filter_map(|(pattern, targets)| {
                let (prefix, suffix) = pattern.split_once('*')?;
                let capture = specifier.strip_prefix(prefix)?.strip_suffix(suffix)?;
                Some((prefix.len(), targets.as_slice(), capture))
            })
            .max_by_key(|(prefix, _, _)| *prefix)
            .map(|(_, targets, capture)| (targets, capture))
    }
}

fn parse(text: &str) -> Option<EcmaConfig> {
    let mut parser = Parser::new();
    if parser
        .set_language(&Language::JavaScript.grammar())
        .is_err()
    {
        return None;
    }
    let input = format!("({text}\n)");
    let tree = parser.parse(&input, None)?;
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    let mut cursor = root.walk();
    let object = root
        .named_children(&mut cursor)
        .find(|node| !node.is_extra())?;
    let object = object.named_child(0)?.named_child(0)?;
    let options = property(object, &input, "compilerOptions")?;
    let base_url = property(options, &input, "baseUrl")
        .and_then(|value| string(value, &input))
        .map(str::to_owned);
    let paths = property(options, &input, "paths")
        .into_iter()
        .flat_map(|paths| pairs(paths, &input))
        .filter(|(pattern, value)| pattern.matches('*').count() <= 1 && value.kind() == "array")
        .map(|(pattern, value)| {
            let mut cursor = value.walk();
            let targets = value
                .named_children(&mut cursor)
                .filter_map(|node| string(node, &input))
                .filter(|target| target.matches('*').count() <= 1)
                .map(str::to_owned)
                .collect();
            (pattern.to_owned(), targets)
        })
        .collect();
    Some(EcmaConfig { base_url, paths })
}

fn property<'a>(node: Node<'a>, text: &str, name: &str) -> Option<Node<'a>> {
    pairs(node, text)
        .into_iter()
        .rfind(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

fn pairs<'tree, 'text>(node: Node<'tree>, text: &'text str) -> Vec<(&'text str, Node<'tree>)> {
    if node.kind() != "object" {
        return Vec::new();
    }
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter_map(|pair| {
            let key = string(pair.child_by_field_name("key")?, text)?;
            Some((key, pair.child_by_field_name("value")?))
        })
        .collect()
}

fn string<'a>(node: Node<'_>, text: &'a str) -> Option<&'a str> {
    if node.kind() != "string" {
        return None;
    }
    let text = text
        .get(node.byte_range())?
        .strip_prefix('"')?
        .strip_suffix('"')?;
    (!text.contains('\\')).then_some(text)
}
