use codeview_model::DependencyTarget;

use crate::UnresolvedReference;

use super::{Lookup, config::Config, path};

pub(super) fn is_package_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    std::path::Path::new(name).extension() == Some(std::ffi::OsStr::new("go"))
        && !name.ends_with("_test.go")
        && !name.starts_with(['.', '_'])
}

pub(super) fn module_name(source: &str) -> Option<&str> {
    source.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        if words.next()? != "module" {
            return None;
        }
        words.next().map(|name| name.trim_matches('"'))
    })
}

pub(super) fn resolve(
    lookup: &mut Lookup<'_>,
    reference: UnresolvedReference<'_>,
) -> Vec<DependencyTarget> {
    let specifier = reference.specifier();
    let directory = path::parent(reference.source().path().as_str());
    if specifier.starts_with("./") || specifier.starts_with("../") {
        return path::join(directory, specifier).map_or_else(Vec::new, |dir| package(lookup, &dir));
    }
    for ancestor in path::ancestors(directory) {
        let Some(manifest) = path::join(ancestor, "go.mod") else {
            continue;
        };
        let Some(Config::Go(module)) = lookup.config(&manifest) else {
            continue;
        };
        if let Some(suffix) = module_suffix(specifier, module) {
            return path::join(ancestor, suffix).map_or_else(Vec::new, |dir| package(lookup, &dir));
        }
        break;
    }
    for candidate in path::ancestors(specifier).take_while(|candidate| !candidate.is_empty()) {
        if let Some(manifest) = lookup.go_module(candidate) {
            let folder = path::parent(manifest.path().as_str());
            return module_suffix(specifier, candidate)
                .and_then(|suffix| path::join(folder, suffix))
                .map_or_else(Vec::new, |dir| package(lookup, &dir));
        }
    }
    vec![DependencyTarget::External]
}

fn module_suffix<'a>(specifier: &'a str, module: &str) -> Option<&'a str> {
    let suffix = specifier.strip_prefix(module)?;
    if suffix.is_empty() {
        Some(suffix)
    } else {
        suffix.strip_prefix('/')
    }
}

fn package(lookup: &mut Lookup<'_>, directory: &str) -> Vec<DependencyTarget> {
    lookup
        .go_folder(directory)
        .cloned()
        .map(DependencyTarget::Resolved)
        .collect()
}
