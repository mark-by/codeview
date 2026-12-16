use codeview_model::DependencyKind;
use tree_sitter::Node;

use crate::pipeline::{
    ExtractionError,
    extract::RawDependency,
    syntax::{node_range, node_text},
};

pub(super) fn dependency(
    node: Node<'_>,
    source: &str,
) -> Result<Option<Vec<RawDependency>>, ExtractionError> {
    let Some(name) = node.child_by_field_name("macro") else {
        return Ok(None);
    };
    if !matches!(
        node_text(name, source)?,
        "include" | "include_str" | "include_bytes"
    ) {
        return Ok(None);
    }
    let mut cursor = node.walk();
    let Some(tree) = node
        .named_children(&mut cursor)
        .find(|n| n.kind() == "token_tree")
    else {
        return Ok(None);
    };
    let mut arguments = arguments(tree).into_iter();
    let Some(value) = arguments.next().and_then(|arg| evaluate(&arg, source)) else {
        return Ok(None);
    };
    // Маркер `/` обозначает путь от Cargo.toml, а не абсолютный путь ОС.
    if arguments.next().is_some()
        || value.path.is_empty()
        || value.path.starts_with('/') != value.manifest
    {
        return Ok(None);
    }
    Ok(Some(vec![RawDependency::new(
        value.path,
        DependencyKind::Include,
        node_range(tree)?,
    )]))
}

fn arguments(tree: Node<'_>) -> Vec<Vec<Node<'_>>> {
    let mut cursor = tree.walk();
    let count = tree.child_count().saturating_sub(2);
    let mut args = vec![Vec::new()];
    for token in tree.children(&mut cursor).skip(1).take(count) {
        if token.kind() == "," {
            args.push(Vec::new());
        } else if !token.is_extra()
            && let Some(arg) = args.last_mut()
        {
            arg.push(token);
        }
    }
    if args.last().is_some_and(Vec::is_empty) {
        args.pop();
    }
    args
}

#[derive(Default)]
struct Value {
    path: String,
    manifest: bool,
}

fn evaluate(expr: &[Node<'_>], source: &str) -> Option<Value> {
    match expr {
        [literal] => Some(Value {
            path: string(*literal, source)?.into(),
            manifest: false,
        }),
        [name, bang, tree] if bang.kind() == "!" && tree.kind() == "token_tree" => {
            let args = arguments(*tree);
            match node_text(*name, source).ok()? {
                "concat" => concatenate(args, source),
                "env" if matches!(args.as_slice(), [arg] if matches!(arg.as_slice(), [literal] if string(*literal, source) == Some("CARGO_MANIFEST_DIR"))) => {
                    Some(Value {
                        path: String::new(),
                        manifest: true,
                    })
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn concatenate(args: Vec<Vec<Node<'_>>>, source: &str) -> Option<Value> {
    let mut result = Value::default();
    for arg in args {
        let next = evaluate(&arg, source)?;
        if next.manifest {
            if result.manifest || !result.path.is_empty() {
                return None;
            }
            result.manifest = true;
        }
        result.path.push_str(&next.path);
    }
    Some(result)
}

fn string<'a>(node: Node<'_>, source: &'a str) -> Option<&'a str> {
    let spelling = node_text(node, source).ok()?;
    match node.kind() {
        "string_literal" if !spelling.contains('\\') => {
            spelling.strip_prefix('"')?.strip_suffix('"')
        }
        "raw_string_literal" => {
            let (hashes, body) = spelling.strip_prefix('r')?.split_once('"')?;
            body.strip_suffix(hashes)?.strip_suffix('"')
        }
        _ => None,
    }
}
