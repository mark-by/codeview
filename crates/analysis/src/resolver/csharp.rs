use std::collections::BTreeSet;

use codeview_model::DependencyTarget;

use crate::{AnalysisDelta, SymbolKind, UnresolvedReference};

use super::Lookup;

pub(super) fn declarations(delta: &AnalysisDelta) -> BTreeSet<String> {
    delta
        .symbols()
        .iter()
        .filter_map(|symbol| match symbol.kind() {
            SymbolKind::Namespace
            | SymbolKind::Class
            | SymbolKind::Struct
            | SymbolKind::Interface
            | SymbolKind::Enum
            | SymbolKind::Type => Some(qualified(&symbol.id().path().join("."))),
            SymbolKind::Function
            | SymbolKind::Method
            | SymbolKind::Trait
            | SymbolKind::TypeAlias
            | SymbolKind::Module => None,
        })
        .collect()
}

fn qualified(name: &str) -> String {
    let compact: String = name.chars().filter(|ch| !ch.is_whitespace()).collect();
    compact
        .strip_prefix("global::")
        .map_or_else(|| compact.clone(), str::to_owned)
}

pub(super) fn resolve(
    lookup: &mut Lookup<'_>,
    reference: UnresolvedReference<'_>,
) -> Vec<DependencyTarget> {
    let name = qualified(reference.specifier());
    let files: Vec<_> = lookup
        .namespace(&name)
        .filter(|file| *file != reference.source())
        .cloned()
        .map(DependencyTarget::Resolved)
        .collect();
    if !files.is_empty() {
        return files;
    }
    let prefix = name.split('.').next();
    if matches!(prefix, Some("System" | "Microsoft")) {
        vec![DependencyTarget::External]
    } else {
        Vec::new()
    }
}
