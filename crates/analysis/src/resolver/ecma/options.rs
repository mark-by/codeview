use std::collections::BTreeMap;

use tree_sitter::Parser;

use crate::pipeline::jsonc::{pairs, property, string, with_object};

#[derive(Debug, Default)]
pub(in crate::pipeline::resolver) struct EcmaConfig {
    pub(super) base_url: Option<String>,
    paths: BTreeMap<String, Vec<String>>,
}

impl EcmaConfig {
    pub(in crate::pipeline::resolver) fn parse(text: &str) -> Self {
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
        .set_language(&tree_sitter_javascript::LANGUAGE.into())
        .is_err()
    {
        return None;
    }
    with_object(&mut parser, text, |object, input| {
        let options = property(object, input, "compilerOptions")?;
        let base_url = property(options, input, "baseUrl")
            .and_then(|value| string(value, input))
            .map(str::to_owned);
        let paths = property(options, input, "paths")
            .into_iter()
            .flat_map(|paths| pairs(paths, input))
            .filter(|(pattern, value)| pattern.matches('*').count() <= 1 && value.kind() == "array")
            .map(|(pattern, value)| {
                let mut cursor = value.walk();
                let targets = value
                    .named_children(&mut cursor)
                    .filter_map(|node| string(node, input))
                    .filter(|target| target.matches('*').count() <= 1)
                    .map(str::to_owned)
                    .collect();
                (pattern.to_owned(), targets)
            })
            .collect();
        Some(EcmaConfig { base_url, paths })
    })?
}
