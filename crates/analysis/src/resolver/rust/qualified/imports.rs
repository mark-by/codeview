use codeview_model::{DependencyKind, DependencyTarget, FileId};

use crate::languages::rust::Item;

use super::{Access, Search};

impl Search<'_, '_> {
    pub(super) fn imports(
        &mut self,
        file: &FileId,
        (imports, parts, access): (&[(String, String)], &[&str], Access),
    ) -> Option<FileId> {
        if access == Access::Public {
            return None;
        }
        let (name, rest) = parts.split_first()?;
        let mut found = None;
        for (binding, specifier) in imports {
            let is_glob = binding == "*";
            if !is_glob && binding != name {
                continue;
            }
            let resolved = super::super::resolve_import(
                self.lookup,
                None,
                super::super::ImportContext {
                    source: file,
                    kind: DependencyKind::Import,
                    specifier,
                    inline: "",
                },
            );
            let Some(target) = resolved.into_iter().find_map(|target| match target {
                DependencyTarget::Resolved(file) => Some(file),
                DependencyTarget::External | DependencyTarget::Unresolved => None,
            }) else {
                continue;
            };
            let target = if is_glob {
                self.follow(target, (parts, access))
            } else {
                self.imported(target, (specifier, rest, access))
            };
            let Some(target) = target else {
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

    fn imported(
        &mut self,
        file: FileId,
        (specifier, rest, access): (&str, &[&str], Access),
    ) -> Option<FileId> {
        let name = specifier
            .split("::")
            .last()
            .unwrap_or("")
            .trim()
            .trim_start_matches("r#");
        let kind = self
            .lookup
            .rust_surface(&file)
            .and_then(|surface| surface.items.get(name))
            .map(|(kind, _)| *kind);
        match kind {
            _ if rest.is_empty() && kind.is_some() => Some(file),
            Some(Item::Associated) if rest.len() == 1 => Some(file),
            Some(Item::Module) => self.follow(file, (rest, access)),
            Some(Item::Value | Item::Associated) => None,
            None => {
                let mut path = vec![name];
                path.extend_from_slice(rest);
                self.follow(file, (&path, Access::Reexport))
            }
        }
    }
}
