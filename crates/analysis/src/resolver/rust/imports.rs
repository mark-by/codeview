use codeview_model::{DependencyKind, DependencyTarget, FileId};

use crate::{AnalysisDelta, SymbolKind};

use super::{
    Lookup, cargo, crate_directory, crate_file, inside, module_directory, module_file, path,
    target, use_path,
};

#[derive(Clone, Copy)]
pub(super) struct ImportContext<'a> {
    pub(super) source: &'a FileId,
    pub(super) kind: DependencyKind,
    pub(super) specifier: &'a str,
    pub(super) inline: &'a str,
}

pub(super) fn resolve_import(
    lookup: &mut Lookup<'_>,
    delta: Option<&AnalysisDelta>,
    import: ImportContext<'_>,
) -> Vec<DependencyTarget> {
    let source = import.source.path().as_str();
    let package = cargo::package(lookup, path::parent(source));
    let crate_dir = crate_directory(source, package.as_ref().map(|package| package.directory));
    let file_dir = module_directory(source, crate_dir);
    let Some(local_dir) = path::join(&file_dir, import.inline) else {
        return Vec::new();
    };
    let specifier: String = import
        .specifier
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    if import.kind == DependencyKind::Module {
        return target(module_file(lookup, &local_dir, &specifier));
    }
    let mut parts = specifier.trim_start_matches("::").split("::");
    let first = parts.next().unwrap_or("");
    if matches!(first, "std" | "core" | "alloc") {
        return vec![DependencyTarget::External];
    }
    let destination = match first {
        "crate" => {
            let root = crate_file(lookup, source, crate_dir);
            let first_item = parts.clone().next();
            let owner = root.filter(|file| crate_owner(lookup, delta, (file, first_item)));
            use_path(lookup, (crate_dir, owner), parts)
        }
        "self" => {
            let first_item = parts.clone().next();
            let declares = match delta {
                Some(delta) if delta.file() == import.source => declares_item(delta, first_item),
                _ => first_item
                    .is_none_or(|name| name == "*" || lookup.rust_item(import.source, name)),
            };
            let owner = declares.then(|| import.source.clone());
            use_path(lookup, (&local_dir, owner), parts)
        }
        "super" => {
            let scope = Scope {
                source: import.source,
                crate_dir,
                file_dir: &file_dir,
                local_dir: &local_dir,
            };
            within_parent(lookup, &scope, &specifier)
        }
        _ => {
            let Some(first_file) = module_file(lookup, crate_dir, first) else {
                return vec![dependency_target(lookup, delta, (package.as_ref(), first))];
            };
            let Some(directory) = path::join(crate_dir, first) else {
                return Vec::new();
            };
            use_path(lookup, (&directory, Some(first_file)), parts)
        }
    };
    target(destination)
}

fn dependency_target(
    lookup: &mut Lookup<'_>,
    delta: Option<&AnalysisDelta>,
    (package, name): (Option<&cargo::Package<'_>>, &str),
) -> DependencyTarget {
    if delta.is_some_and(|delta| {
        delta
            .symbols()
            .iter()
            .any(|item| item.kind() == SymbolKind::Module && item.id().path() == [name])
    }) {
        return DependencyTarget::Unresolved;
    }
    package
        .and_then(|package| package.dependency(lookup, name.trim_start_matches("r#")))
        .unwrap_or(DependencyTarget::External)
}

fn crate_owner(
    lookup: &mut Lookup<'_>,
    delta: Option<&AnalysisDelta>,
    (file, item): (&FileId, Option<&str>),
) -> bool {
    match delta {
        Some(delta) if file == delta.file() => declares_item(delta, item),
        _ => item.is_none_or(|name| name == "*" || lookup.rust_item(file, name)),
    }
}

struct Scope<'a> {
    source: &'a FileId,
    crate_dir: &'a str,
    file_dir: &'a str,
    local_dir: &'a str,
}

fn within_parent(lookup: &mut Lookup<'_>, scope: &Scope<'_>, specifier: &str) -> Option<FileId> {
    let segments = specifier.split("::");
    let levels = segments.clone().take_while(|part| *part == "super").count();
    let parent = path::ancestors(scope.local_dir).nth(levels)?;
    if !inside(parent, scope.crate_dir) {
        return None;
    }
    let owner = if parent == scope.crate_dir {
        crate_file(lookup, scope.source.path().as_str(), scope.crate_dir)
    } else if inside(parent, scope.file_dir) {
        Some(scope.source.clone())
    } else {
        module_file(lookup, "", parent)
    };
    use_path(lookup, (parent, owner), segments.skip(levels))
}

fn declares_item(delta: &AnalysisDelta, name: Option<&str>) -> bool {
    name.is_none_or(|name| {
        name == "*"
            || delta.symbols().iter().any(|symbol| {
                symbol.kind() != SymbolKind::Module
                    && symbol.id().path().last().is_some_and(|item| item == name)
            })
    })
}
