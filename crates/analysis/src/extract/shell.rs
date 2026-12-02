use std::collections::{BTreeMap, BTreeSet};

use codeview_model::DependencyKind;
use tree_sitter::Node;

use crate::{AnalysisInput, output::Extraction, syntax::text_range};

pub(super) fn extract(input: &AnalysisInput, root: Node<'_>) -> Extraction {
    let source = input.source();
    let mut bindings = Bindings::default();
    let mut commands = Vec::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        match node.kind() {
            "variable_assignment" => bindings.observe(node, source),
            "command" if !node.has_error() => commands.push(node),
            "comment" | "heredoc_body" | "ERROR" => continue,
            _ => {}
        }
        pending.extend(
            (0..node.named_child_count())
                .rev()
                .filter_map(|index| node.named_child(index)),
        );
    }

    let mut result = Extraction::default();
    for command in commands {
        if let Some((word, path, kind)) = command_path(command, source, &bindings) {
            result.push_dependency(
                input,
                (path, kind, text_range(word.start_byte(), word.end_byte())),
            );
        }
    }
    result
}

#[derive(Default)]
struct Bindings<'a> {
    anchors: BTreeMap<&'a str, Option<usize>>,
    python: BTreeMap<&'a str, usize>,
    other_commands: BTreeSet<&'a str>,
}

impl<'a> Bindings<'a> {
    fn observe(&mut self, node: Node<'_>, source: &'a str) {
        let Some(name) = node
            .child_by_field_name("name")
            .filter(|n| n.kind() == "variable_name")
        else {
            return;
        };
        let name = &source[name.byte_range()];
        let Some(value) = node.child_by_field_name("value") else {
            self.anchors.insert(name, None);
            return;
        };
        let value_text = &source[value.byte_range()];
        let anchor = (node
            .parent()
            .is_some_and(|parent| parent.kind() == "program")
            && script_directory(value_text))
        .then_some(node.end_byte());
        self.anchors
            .entry(name)
            .and_modify(|previous| *previous = None)
            .or_insert(anchor);
        let (literal, quote) = unquote(value_text);
        if python_name(literal)
            || (quote != Some('\'')
                && literal
                    .strip_prefix("${")
                    .and_then(|v| v.strip_suffix('}'))
                    .and_then(|v| v.split_once(":-"))
                    .is_some_and(|(_, default)| python_name(default)))
        {
            self.python
                .entry(name)
                .and_modify(|offset| *offset = (*offset).min(node.end_byte()))
                .or_insert(node.end_byte());
        } else if quote == Some('\'') || !literal.contains(['$', '`']) {
            self.other_commands.insert(name);
        }
    }

    fn local_path(&self, word: Node<'_>, source: &'a str) -> Option<&'a str> {
        let (text, quote) = unquote(&source[word.byte_range()]);
        let path = if quote != Some('\'') && text.starts_with('$') {
            let (variable, suffix) = text.split_once('/')?;
            let name = variable_name(variable)?;
            let offset = self.anchors.get(name).copied().flatten()?;
            if offset >= word.start_byte() {
                return None;
            }
            suffix
        } else {
            text
        };
        (!path.is_empty()
            && !path.starts_with(['/', '-', '~'])
            && !path.ends_with('/')
            && !path.contains([
                '$', '`', '\\', '\0', '*', '?', '[', ']', '{', '}', '\'', '"',
            ]))
        .then_some(path)
    }
}

fn script_directory(value: &str) -> bool {
    // Узнаём только идиому каталога текущего скрипта. Подстановку команд не исполняем.
    let (value, quote) = unquote(value);
    if quote == Some('\'') {
        return false;
    }
    let Some((cd, pwd)) = value
        .strip_prefix("$(cd ")
        .and_then(|v| v.strip_suffix(')'))
        .and_then(|v| v.split_once("&&"))
    else {
        return false;
    };
    let Some(dirname) = cd
        .trim()
        .strip_prefix("\"$(dirname ")
        .and_then(|v| v.strip_suffix(")\""))
    else {
        return false;
    };
    pwd.trim() == "pwd" && matches!(dirname.trim(), r#""${BASH_SOURCE[0]}""# | r#""$0""#)
}

fn command_path<'a, 'tree>(
    node: Node<'tree>,
    source: &'a str,
    bindings: &Bindings<'a>,
) -> Option<(Node<'tree>, &'a str, DependencyKind)> {
    let name = node.child_by_field_name("name")?;
    let (text, quote) = unquote(&source[name.byte_range()]);
    let argument = || node.child_by_field_name("argument");
    let (word, kind) = match text {
        "source" | "." => (argument()?, DependencyKind::Include),
        "bash" | "sh" => (argument()?, DependencyKind::Reference),
        _ if python_name(text)
            || (quote != Some('\'')
                && variable_name(text).is_some_and(|variable| {
                    !bindings.other_commands.contains(variable)
                        && bindings
                            .python
                            .get(variable)
                            .is_some_and(|offset| *offset < name.start_byte())
                })) =>
        {
            let word = argument()?;
            let path = bindings.local_path(word, source)?;
            return path
                .ends_with(".py")
                .then_some((word, path, DependencyKind::Reference));
        }
        _ if text.contains('/') => (name, DependencyKind::Reference),
        _ => return None,
    };
    Some((word, bindings.local_path(word, source)?, kind))
}

fn unquote(text: &str) -> (&str, Option<char>) {
    for quote in ['"', '\''] {
        if let Some(inner) = text
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return (inner, Some(quote));
        }
    }
    (text, None)
}

fn python_name(text: &str) -> bool {
    text.strip_prefix("python").is_some_and(|version| {
        version
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
    })
}

fn variable_name(text: &str) -> Option<&str> {
    let name = text.strip_prefix('$')?;
    let name = name
        .strip_prefix('{')
        .and_then(|inner| inner.strip_suffix('}'))
        .unwrap_or(name);
    let mut bytes = name.bytes();
    (bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
    .then_some(name)
}
