use codeview_model::DependencyKind;
use markdown::{ParseOptions, mdast::Node};

use crate::{AnalysisError, AnalysisInput, output::Extraction, syntax::text_range};

pub(crate) fn extract(input: &AnalysisInput) -> Result<Extraction, AnalysisError> {
    let tree = markdown::to_mdast(input.source(), &ParseOptions::gfm())
        .map_err(AnalysisError::MarkdownParse)?;
    let mut extraction = Extraction::default();
    let mut pending = vec![&tree];
    while let Some(node) = pending.pop() {
        if let (Some(destination), Some(position)) =
            (destination(node).and_then(local_path), node.position())
        {
            extraction.push_dependency(
                input,
                (
                    destination,
                    DependencyKind::Reference,
                    text_range(position.start.offset, position.end.offset),
                ),
            );
        }
        if let Some(children) = node.children() {
            pending.extend(children.iter().rev());
        }
    }
    Ok(extraction)
}

fn destination(node: &Node) -> Option<&str> {
    match node {
        Node::Link(link) => Some(&link.url),
        Node::Image(image) => Some(&image.url),
        _ => None,
    }
}

fn local_path(destination: &str) -> Option<&str> {
    let path = destination
        .split_once(['#', '?'])
        .map_or(destination, |(path, _)| path);
    (!path.is_empty()
        && !path.starts_with('/')
        && !path.ends_with('/')
        && !path.contains([':', '\\', '\0']))
    .then_some(path)
}
