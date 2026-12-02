use codeview_model::{DependencyKind, DependencyTarget, FileId};

use crate::{AnalysisDelta, SymbolKind, UnresolvedReference};

use super::{Lookup, cargo, path, target};

mod imports;
mod qualified;

use imports::{ImportContext, resolve_import};

pub(super) fn resolve(
    lookup: &mut Lookup<'_>,
    delta: &AnalysisDelta,
    reference: UnresolvedReference<'_>,
) -> Vec<DependencyTarget> {
    let source = reference.source().path().as_str();
    let package = cargo::package(lookup, path::parent(source));
    if reference.kind() == DependencyKind::Include {
        let (base, relative) = match reference.specifier().strip_prefix('/') {
            Some(relative) => {
                let Some(package) = package else {
                    return Vec::new();
                };
                (package.directory, relative)
            }
            None => (path::parent(source), reference.specifier()),
        };
        return target(path::join(base, relative).and_then(|file| lookup.file(&file)));
    }
    if reference.kind() == DependencyKind::Reference {
        return target(qualified::resolve(
            lookup,
            delta,
            (package.as_ref(), reference),
        ));
    }
    let inline = inline_path(delta, reference);
    resolve_import(
        lookup,
        Some(delta),
        ImportContext {
            source: reference.source(),
            kind: reference.kind(),
            specifier: reference.specifier(),
            inline: &inline,
        },
    )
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
