mod manifest;
mod syntax;

use codeview_model::DependencyTarget;

use super::{Lookup, config::Config, path};
use manifest::Dependency;
pub(super) use manifest::Manifest;

pub(super) struct Package<'a> {
    pub(super) directory: &'a str,
    manifest: &'a Manifest,
}

pub(super) fn package<'a, 'b>(lookup: &mut Lookup<'b>, directory: &'a str) -> Option<Package<'a>>
where
    'b: 'a,
{
    path::ancestors(directory).find_map(|directory| {
        let manifest = read(lookup, directory)?;
        manifest.name.as_ref()?;
        Some(Package {
            directory,
            manifest,
        })
    })
}

impl Package<'_> {
    pub(super) fn dependency(
        &self,
        lookup: &mut Lookup<'_>,
        name: &str,
    ) -> Option<DependencyTarget> {
        let (key, dependency) = self
            .manifest
            .dependencies
            .iter()
            .find(|(key, _)| key.replace('-', "_") == name)?;
        let (base, dependency) = if dependency.workspace {
            let Some(inherited) = self.inherited(lookup, key) else {
                return Some(DependencyTarget::Unresolved);
            };
            inherited
        } else {
            (self.directory.to_owned(), dependency)
        };
        Some(library(lookup, &base, (key, dependency)))
    }

    fn inherited<'a>(
        &self,
        lookup: &mut Lookup<'a>,
        key: &str,
    ) -> Option<(String, &'a Dependency)> {
        let (directory, manifest) = if let Some(workspace) = &self.manifest.workspace_path {
            let directory = path::join(self.directory, workspace)?;
            let manifest = read(lookup, &directory)?;
            (directory, manifest)
        } else {
            path::ancestors(self.directory).find_map(|directory| {
                let manifest = read(lookup, directory)?;
                manifest.workspace.then(|| (directory.to_owned(), manifest))
            })?
        };
        Some((directory, manifest.workspace_dependencies.get(key)?))
    }
}

fn library(
    lookup: &mut Lookup<'_>,
    base: &str,
    (key, dependency): (&str, &Dependency),
) -> DependencyTarget {
    let Some(relative) = &dependency.path else {
        return DependencyTarget::External;
    };
    let Some(directory) = path::join(base, relative) else {
        return DependencyTarget::External;
    };
    let expected = dependency.package.as_deref().unwrap_or(key);
    let Some(manifest) =
        read(lookup, &directory).filter(|manifest| manifest.name.as_deref() == Some(expected))
    else {
        return DependencyTarget::Unresolved;
    };
    // Граф хранит связь с библиотекой, но не определяет, где она объявляет или реэкспортирует имя.
    let entry = manifest.lib_path.as_deref().unwrap_or("src/lib.rs");
    path::join(&directory, entry)
        .and_then(|path| lookup.file(&path))
        .map_or(DependencyTarget::Unresolved, DependencyTarget::Resolved)
}

fn read<'a>(lookup: &mut Lookup<'a>, directory: &str) -> Option<&'a Manifest> {
    let Config::Rust(manifest) = lookup.config(&path::join(directory, "Cargo.toml")?)? else {
        return None;
    };
    Some(manifest)
}
