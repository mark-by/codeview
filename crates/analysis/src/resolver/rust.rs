use codeview_model::{DependencyKind, DependencyTarget, FileId};

use crate::{AnalysisDelta, SymbolKind, UnresolvedReference};

use super::{Lookup, cargo, path, target};

pub(super) fn resolve(
    lookup: &mut Lookup<'_>,
    delta: &AnalysisDelta,
    reference: UnresolvedReference<'_>,
) -> Vec<DependencyTarget> {
    let source = reference.source().path().as_str();
    let package = cargo::package(lookup, path::parent(source));
    let crate_dir = crate_directory(source, package.as_ref().map(|package| package.directory));
    let file_dir = module_directory(source, crate_dir);
    let inline = inline_path(delta, reference);
    let Some(local_dir) = path::join(&file_dir, &inline) else {
        return Vec::new();
    };
    let specifier: String = reference
        .specifier()
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    if reference.kind() == DependencyKind::Module {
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
            let owner =
                declares_item(delta, parts.clone().next()).then(|| reference.source().clone());
            use_path(lookup, (&local_dir, owner), parts)
        }
        "super" => {
            let scope = Scope {
                source: reference.source(),
                crate_dir,
                file_dir: &file_dir,
                local_dir: &local_dir,
            };
            within_parent(lookup, scope, &specifier)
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
    delta: &AnalysisDelta,
    (package, name): (Option<&cargo::Package<'_>>, &str),
) -> DependencyTarget {
    if delta
        .symbols()
        .iter()
        .any(|item| item.kind() == SymbolKind::Module && item.id().path() == [name])
    {
        return DependencyTarget::Unresolved;
    }
    package
        .and_then(|package| package.dependency(lookup, name.trim_start_matches("r#")))
        .unwrap_or(DependencyTarget::External)
}

fn crate_owner(
    lookup: &mut Lookup<'_>,
    delta: &AnalysisDelta,
    (file, item): (&FileId, Option<&str>),
) -> bool {
    if file == delta.file() {
        declares_item(delta, item)
    } else {
        item.is_none_or(|name| name == "*" || lookup.rust_item(file, name))
    }
}

struct Scope<'a> {
    source: &'a FileId,
    crate_dir: &'a str,
    file_dir: &'a str,
    local_dir: &'a str,
}

fn within_parent(lookup: &mut Lookup<'_>, scope: Scope<'_>, specifier: &str) -> Option<FileId> {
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

fn inside(path: &str, base: &str) -> bool {
    base.is_empty()
        || path == base
        || path
            .strip_prefix(base)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

fn crate_directory<'a>(source: &'a str, package: Option<&'a str>) -> &'a str {
    let folder = path::parent(source);
    if let Some(candidate) = package {
        let relative = source
            .strip_prefix(candidate)
            .unwrap_or(source)
            .trim_start_matches('/');
        if relative.starts_with("src/") {
            if relative.starts_with("src/bin/") {
                return path::ancestors(folder)
                    .find(|path| path.ends_with("/src/bin") || path == &"src/bin")
                    .unwrap_or(folder);
            }
            return path::ancestors(folder)
                .find(|path| path::parent(path) == candidate)
                .unwrap_or(folder);
        }
        return candidate;
    }
    path::ancestors(folder)
        .find(|folder| matches!(folder.rsplit('/').next(), Some("src")))
        .unwrap_or("")
}

fn module_directory(source: &str, crate_dir: &str) -> String {
    let folder = path::parent(source);
    let name = source.rsplit('/').next().unwrap_or(source);
    if name == "mod.rs" || (folder == crate_dir && matches!(name, "lib.rs" | "main.rs")) {
        return folder.to_owned();
    }
    path::join(folder, name.trim_end_matches(".rs")).unwrap_or_else(|| folder.to_owned())
}

fn inline_path(delta: &AnalysisDelta, reference: UnresolvedReference<'_>) -> String {
    delta
        .symbols()
        .iter()
        .filter(|symbol| {
            symbol.kind() == SymbolKind::Module
                && symbol.range().start() < reference.range().start()
                && symbol.range().end() >= reference.range().end()
        })
        .max_by_key(|module| module.id().path().len())
        .map_or_else(String::new, |module| {
            let names = module.id().path();
            if reference.kind() == DependencyKind::Module {
                names
                    .split_last()
                    .map_or_else(String::new, |(_, parents)| parents.join("/"))
            } else {
                names.join("/")
            }
        })
}

fn crate_file(lookup: &mut Lookup<'_>, source: &str, dir: &str) -> Option<FileId> {
    if path::parent(source) == dir && source.rsplit('/').next() == Some("main.rs") {
        return lookup.file(source);
    }
    ["lib.rs", "main.rs"]
        .into_iter()
        .find_map(|name| lookup.file(&path::join(dir, name)?))
}

fn module_file(lookup: &mut Lookup<'_>, dir: &str, module: &str) -> Option<FileId> {
    let stem = path::join(dir, module.trim_start_matches("r#"))?;
    lookup
        .file(&format!("{stem}.rs"))
        .or_else(|| lookup.file(&format!("{stem}/mod.rs")))
}

fn use_path<'a>(
    lookup: &mut Lookup<'_>,
    origin: (&str, Option<FileId>),
    parts: impl Iterator<Item = &'a str>,
) -> Option<FileId> {
    let (directory, owner) = origin;
    let mut parts = parts.peekable();
    let mut folder = directory.to_owned();
    let mut file = owner;
    while let Some(part) = parts.next() {
        if part == "*" {
            return file;
        }
        if let Some(module) = module_file(lookup, &folder, part) {
            file = Some(module);
            folder = path::join(&folder, part.trim_start_matches("r#"))?;
        } else {
            return (parts.peek().is_none()).then_some(file).flatten();
        }
    }
    file
}
