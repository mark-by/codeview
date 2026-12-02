use std::collections::BTreeSet;

use codeview_model::{DependencyTarget, FileId};

use crate::{AnalysisDelta, UnresolvedReference, languages::rust::Item};

use super::{
    Lookup, cargo, crate_directory, crate_file, inline_path, module_directory, module_file, path,
};

pub(super) fn resolve(
    lookup: &mut Lookup<'_>,
    delta: &AnalysisDelta,
    (package, reference): (Option<&cargo::Package<'_>>, UnresolvedReference<'_>),
) -> Option<FileId> {
    let source = reference.source();
    let source_path = source.path().as_str();
    let crate_dir = crate_directory(source_path, package.map(|package| package.directory));
    let mut parts = reference.specifier().trim_start_matches("::").split("::");
    let first = parts.next()?;
    let mut parts: Vec<_> = parts.collect();
    let inline = inline_path(delta, reference);
    let absolute = reference.specifier().starts_with("::");
    if !absolute && inline.is_empty() {
        let direct = delta
            .rust_surface
            .imports
            .iter()
            .any(|(name, _)| name == first);
        let glob = delta
            .rust_surface
            .imports
            .iter()
            .any(|(name, _)| name == "*");
        if direct {
            return None;
        }
        if glob {
            let mut imported_parts = vec![first];
            imported_parts.extend(parts.iter().copied());
            let root = crate_file(lookup, source_path, crate_dir).unwrap_or_else(|| source.clone());
            let target = Search {
                lookup,
                root,
                active: BTreeSet::new(),
            }
            .follow(source.clone(), (&imported_parts, Access::Local));
            if let Some(target) = target.filter(|target| target != source) {
                return Some(target);
            }
        }
    }
    let (entry, public) = match first {
        "crate" => (crate_file(lookup, source_path, crate_dir)?, false),
        "self" if inline.is_empty() => (source.clone(), false),
        "super" => {
            let extra = parts.iter().take_while(|part| **part == "super").count();
            parts.drain(..extra);
            let folder = path::join(&module_directory(source_path, crate_dir), &inline)?;
            let parent = path::ancestors(&folder).nth(extra + 1)?;
            if !super::inside(parent, crate_dir) {
                return None;
            }
            let owner = if parent == crate_dir {
                crate_file(lookup, source_path, crate_dir)
            } else {
                module_file(lookup, "", parent)
            };
            (owner?, false)
        }
        "self" | "std" | "core" | "alloc" => return None,
        _ => {
            if !absolute && inline.is_empty() && delta.rust_surface.items.contains_key(first) {
                parts.insert(0, first);
                (source.clone(), false)
            } else {
                let package = package?;
                let library = match package.dependency(lookup, first) {
                    Some(DependencyTarget::Resolved(file)) => file,
                    Some(DependencyTarget::External | DependencyTarget::Unresolved) => return None,
                    None if source_path.ends_with("/main.rs") => {
                        package.own_library(lookup, first)?
                    }
                    None => return None,
                };
                (library, true)
            }
        }
    };
    let crate_root = if public {
        entry.clone()
    } else {
        crate_file(lookup, source_path, crate_dir).unwrap_or_else(|| entry.clone())
    };
    let target = Search {
        lookup,
        root: crate_root,
        active: BTreeSet::new(),
    }
    .follow(
        entry,
        (
            &parts,
            if public {
                Access::Public
            } else {
                Access::Local
            },
        ),
    )?;
    (target != *source).then_some(target)
}

struct Search<'a, 'b> {
    lookup: &'a mut Lookup<'b>,
    root: FileId,
    active: BTreeSet<FileId>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Local,
    Public,
    Reexport,
}

impl Search<'_, '_> {
    fn follow(&mut self, file: FileId, (parts, access): (&[&str], Access)) -> Option<FileId> {
        if parts.is_empty() {
            return Some(file);
        }
        if !self.active.insert(file.clone()) {
            return None;
        }
        let result = self.item(&file, (parts, access));
        self.active.remove(&file);
        result
    }

    fn item(&mut self, file: &FileId, (parts, access): (&[&str], Access)) -> Option<FileId> {
        let (name, rest) = parts.split_first()?;
        let surface = self.lookup.rust_surface(file)?;
        match surface.items.get(*name).copied() {
            Some((_, false)) if access == Access::Public => return None,
            Some((Item::Associated | Item::Value, false)) if access == Access::Reexport => {
                return None;
            }
            Some((Item::Value, _)) => return rest.is_empty().then(|| file.clone()),
            Some((Item::Associated, _)) => return (rest.len() <= 1).then(|| file.clone()),
            Some((Item::Module, _)) => {
                let dir = if *file == self.root {
                    path::parent(file.path().as_str()).to_owned()
                } else {
                    module_directory(
                        file.path().as_str(),
                        path::parent(self.root.path().as_str()),
                    )
                };
                let module = module_file(self.lookup, &dir, name)?;
                return self.follow(module, (rest, access));
            }
            None => {}
        }
        self.exports(file, (&surface.exports, parts))
            .or_else(|| self.imports(file, (&surface.imports, parts, access)))
    }

    fn exports(
        &mut self,
        file: &FileId,
        (exports, parts): (&[(String, String)], &[&str]),
    ) -> Option<FileId> {
        let (name, rest) = parts.split_first()?;
        let mut found = None;
        for (export, specifier) in exports {
            let is_glob = export == "*";
            if !is_glob && export != name {
                continue;
            }
            let Some(target) = self.export(file, (specifier, if is_glob { parts } else { rest }))
            else {
                continue;
            };
            if !is_glob {
                return Some(target);
            }
            if found.as_ref().is_some_and(|previous| previous != &target) {
                return None;
            }
            found = Some(target);
        }
        found
    }

    fn export(&mut self, file: &FileId, (specifier, suffix): (&str, &[&str])) -> Option<FileId> {
        let mut path: Vec<_> = specifier
            .split("::")
            .map(|part| part.trim().trim_start_matches("r#"))
            .collect();
        if path.last() == Some(&"*") {
            path.pop();
        }
        let origin = match *path.first()? {
            "crate" => {
                path.remove(0);
                &self.root
            }
            "self" => {
                path.remove(0);
                file
            }
            _ => file,
        };
        path.extend_from_slice(suffix);
        if origin == file {
            self.item_local_export(file, &path)
        } else {
            self.follow(origin.clone(), (&path, Access::Reexport))
        }
    }

    fn item_local_export(&mut self, file: &FileId, path: &[&str]) -> Option<FileId> {
        // Локальный реэкспорт начинает поиск с объявления, а не с самого себя.
        let (name, _) = path.split_first()?;
        self.lookup
            .rust_surface(file)?
            .items
            .contains_key(*name)
            .then(|| self.item(file, (path, Access::Reexport)))
            .flatten()
    }
}

mod imports;
