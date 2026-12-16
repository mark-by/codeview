use std::collections::{BTreeMap, BTreeSet};

use codeview_model::{DocumentRevision, FileId, RootId};
use codeview_source::{SourceChange, SourceFile, SourceSnapshot};

use crate::pipeline::languages::rust::Surface;
use crate::{AnalysisDelta, Language, SymbolKind};

use super::{Key, ResolutionChanges, config::Config, csharp, go, path};

/// Индекс файлов и конфигурации для разрешения без доступа к диску.
#[derive(Debug, Default)]
pub struct ProjectIndex {
    roots: BTreeMap<RootId, RootIndex>,
}

/// Согласованная партия изменений снимка и результатов разбора.
#[derive(Clone, Copy, Debug)]
pub struct ProjectUpdate<'a> {
    snapshot: &'a SourceSnapshot,
    changes: &'a [SourceChange],
    deltas: &'a [AnalysisDelta],
}

impl<'a> ProjectUpdate<'a> {
    /// Использует итоговый снимок после применения изменений файлов.
    pub const fn new(
        snapshot: &'a SourceSnapshot,
        changes: &'a [SourceChange],
        deltas: &'a [AnalysisDelta],
    ) -> Self {
        Self {
            snapshot,
            changes,
            deltas,
        }
    }
}

#[derive(Debug)]
struct Entry {
    file: FileId,
    revision: DocumentRevision,
    config: Option<Config>,
    declarations: BTreeSet<String>,
    rust_items: BTreeSet<String>,
    rust_surface: Surface,
}

#[derive(Debug, Default)]
pub(super) struct RootIndex {
    files: BTreeMap<String, Entry>,
    namespaces: BTreeMap<String, BTreeSet<FileId>>,
    go_folders: BTreeMap<String, BTreeSet<FileId>>,
    go_modules: BTreeMap<String, BTreeSet<FileId>>,
}

impl ProjectIndex {
    /// Строит индекс по снимку. Delta C# и Rust добавляют объявления в индекс.
    /// Delta с устаревшей ревизией не попадают в индекс.
    pub fn from_snapshot(snapshot: &SourceSnapshot, deltas: &[AnalysisDelta]) -> Self {
        let mut index = Self::default();
        let mut changes = ResolutionChanges::default();
        for file in snapshot.files() {
            index.refresh((file.metadata().id(), Some(file)), &mut changes);
        }
        for delta in deltas {
            index.declare(delta, &mut changes);
        }
        index
    }

    /// Обновляет только указанные пути по итоговому снимку.
    /// Delta можно передавать отдельной партией после разбора.
    pub fn update(&mut self, update: ProjectUpdate<'_>) -> ResolutionChanges {
        let ProjectUpdate {
            snapshot,
            changes,
            deltas,
        } = update;
        let mut affected = ResolutionChanges::default();
        let paths: BTreeSet<_> = changes.iter().map(SourceChange::file).collect();
        for file in paths {
            let source = snapshot
                .get(file.path())
                .filter(|source| source.metadata().id() == file);
            self.refresh((file, source), &mut affected);
        }
        for delta in deltas {
            self.declare(delta, &mut affected);
        }
        affected
    }

    fn refresh(&mut self, entry: (&FileId, Option<&SourceFile>), changes: &mut ResolutionChanges) {
        let (file, source) = entry;
        let root = self.roots.entry(file.root()).or_default();
        let path = file.path().as_str();
        let before = root.revision(path);
        let after = source.map(SourceFile::revision);
        if before == after {
            return;
        }
        let keys = changes.0.entry(file.root()).or_default();
        keys.insert(Key::File(path.to_owned()));
        if before.is_none() != after.is_none() && go::is_package_file(path) {
            let directory = path::parent(path).to_owned();
            update_membership(&mut root.go_folders, &directory, (file, after.is_some()));
            keys.insert(Key::GoFolder(directory));
        }
        if let Some(previous) = root.files.remove(path) {
            keys.extend(root.update_module(previous.config.as_ref(), (file, false)));
            if !previous.rust_items.is_empty() {
                keys.insert(Key::RustOutline(path.to_owned()));
            }
            for name in previous.declarations {
                update_membership(&mut root.namespaces, &name, (file, false));
                keys.insert(Key::Namespace(name));
            }
        }
        if let Some(source) = source {
            let config = Config::read(source);
            keys.extend(root.update_module(config.as_ref(), (file, true)));
            root.files.insert(
                path.to_owned(),
                Entry {
                    file: file.clone(),
                    revision: source.revision(),
                    config,
                    declarations: BTreeSet::new(),
                    rust_items: BTreeSet::new(),
                    rust_surface: Surface::default(),
                },
            );
        }
    }

    fn declare(&mut self, delta: &AnalysisDelta, changes: &mut ResolutionChanges) {
        if !matches!(delta.language(), Language::CSharp | Language::Rust) {
            return;
        }
        let file = delta.file();
        let Some(root) = self.roots.get_mut(&file.root()) else {
            return;
        };
        let Some(entry) = root.files.get_mut(file.path().as_str()) else {
            return;
        };
        if entry.revision != delta.revision() {
            return;
        }
        if delta.language() == Language::Rust {
            let names = rust_declarations(delta);
            if names != entry.rust_items || entry.rust_surface != delta.rust_surface {
                entry.rust_items = names;
                entry.rust_surface = delta.rust_surface.clone();
                changes
                    .0
                    .entry(file.root())
                    .or_default()
                    .insert(Key::RustOutline(file.path().as_str().to_owned()));
            }
            return;
        }
        let declarations = csharp::declarations(delta);
        for name in entry.declarations.symmetric_difference(&declarations) {
            update_membership(
                &mut root.namespaces,
                name,
                (file, declarations.contains(name)),
            );
            changes
                .0
                .entry(file.root())
                .or_default()
                .insert(Key::Namespace(name.clone()));
        }
        entry.declarations = declarations;
    }

    pub(super) fn root(&self, id: RootId) -> Option<&RootIndex> {
        self.roots.get(&id)
    }
}

impl RootIndex {
    pub(super) fn rust_surface(&self, path: &str) -> Option<&Surface> {
        Some(&self.files.get(path)?.rust_surface)
    }

    pub(super) fn revision(&self, path: &str) -> Option<DocumentRevision> {
        self.files.get(path).map(|entry| entry.revision)
    }

    pub(super) fn file(&self, path: &str) -> Option<&FileId> {
        self.files.get(path).map(|entry| &entry.file)
    }

    pub(super) fn config(&self, path: &str) -> Option<&Config> {
        self.files.get(path)?.config.as_ref()
    }

    pub(super) fn namespace(&self, name: &str) -> impl Iterator<Item = &FileId> {
        self.namespaces.get(name).into_iter().flatten()
    }

    pub(super) fn go_folder(&self, path: &str) -> impl Iterator<Item = &FileId> {
        self.go_folders.get(path).into_iter().flatten()
    }

    pub(super) fn go_module(&self, name: &str) -> Option<&FileId> {
        self.go_modules.get(name)?.first()
    }

    pub(super) fn rust_item(&self, path: &str, name: &str) -> bool {
        self.files
            .get(path)
            .is_some_and(|entry| entry.rust_items.contains(name))
    }

    fn update_module(
        &mut self,
        config: Option<&Config>,
        membership: (&FileId, bool),
    ) -> Option<Key> {
        if let Some(Config::Go(module)) = config {
            update_membership(&mut self.go_modules, module, membership);
            Some(Key::GoModule(module.clone()))
        } else {
            None
        }
    }
}

fn rust_declarations(delta: &AnalysisDelta) -> BTreeSet<String> {
    delta
        .symbols()
        .iter()
        .filter_map(|symbol| match symbol.id().path() {
            [name] if symbol.kind() != SymbolKind::Module => Some(name.clone()),
            _ => None,
        })
        .collect()
}

fn update_membership(
    index: &mut BTreeMap<String, BTreeSet<FileId>>,
    key: &str,
    membership: (&FileId, bool),
) {
    let (file, present) = membership;
    if present {
        index
            .entry(key.to_owned())
            .or_default()
            .insert(file.clone());
    } else if let Some(members) = index.get_mut(key) {
        members.remove(file);
        if members.is_empty() {
            index.remove(key);
        }
    }
}
