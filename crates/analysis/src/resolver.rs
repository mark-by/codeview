mod cargo;
mod config;
mod csharp;
mod ecma;
mod go;
mod index;
mod path;
mod python;
mod resources;
mod rust;

use std::collections::{BTreeMap, BTreeSet};

use codeview_model::{
    DependencyRecord, DependencyTarget, DocumentRevision, FileId, RootId, TextRange,
};

use super::{
    AnalysisDelta, Language, UnresolvedReference,
    languages::rust::{Item, Surface},
};
use config::Config;
use index::RootIndex;

pub use index::{ProjectIndex, ProjectUpdate};

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    File(String),
    Namespace(String),
    GoFolder(String),
    GoModule(String),
    RustOutline(String),
}

/// Ключи разрешения, которые изменились при применении партии изменений.
#[derive(Debug, Default)]
pub struct ResolutionChanges(BTreeMap<RootId, BTreeSet<Key>>);

/// Разрешённые зависимости ревизии файла и входы для последующей инвалидации.
#[derive(Debug)]
pub struct Resolution {
    source: FileId,
    revision: DocumentRevision,
    dependencies: Vec<DependencyRecord>,
    inputs: ResolutionInputs,
}

/// Входы для повторного разрешения без самих записей графа.
#[derive(Debug)]
pub struct ResolutionInputs {
    root: RootId,
    observed: BTreeSet<Key>,
}

impl Resolution {
    /// Возвращает исходный файл.
    pub const fn source(&self) -> &FileId {
        &self.source
    }

    /// Возвращает ревизию исходного файла.
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Возвращает записи для графа. Один импорт пакета может дать несколько связей.
    pub fn dependencies(&self) -> &[DependencyRecord] {
        &self.dependencies
    }

    /// Передаёт записи графу, а наблюдаемые ключи оставляет для инвалидации.
    pub fn into_parts(self) -> (Vec<DependencyRecord>, ResolutionInputs) {
        (self.dependencies, self.inputs)
    }

    /// Возвращает true, если нужно повторить разрешение или удалить результат.
    pub fn is_affected_by(&self, changes: &ResolutionChanges) -> bool {
        self.inputs.is_affected_by(changes)
    }
}

impl ResolutionInputs {
    /// Проверяет изменения наблюдаемых ключей в корне исходного файла.
    pub fn is_affected_by(&self, changes: &ResolutionChanges) -> bool {
        changes
            .0
            .get(&self.root)
            .is_some_and(|changed| !changed.is_disjoint(&self.observed))
    }
}

impl ProjectIndex {
    /// Разрешает ссылки из delta. Возвращает `None`, если источник отсутствует или устарел.
    pub fn resolve(&self, delta: &AnalysisDelta) -> Option<Resolution> {
        let root = self.root(delta.file().root())?;
        let source = delta.file();
        let path = source.path().as_str();
        if root.revision(path)? != delta.revision() {
            return None;
        }
        let mut lookup = Lookup {
            root,
            observed: BTreeSet::from([Key::File(path.to_owned())]),
        };
        let mut dependencies = Vec::new();
        for reference in delta.unresolved_references() {
            let targets = lookup.resolve(delta, reference);
            if targets.is_empty() {
                dependencies.push(reference.dependency().clone());
            } else {
                dependencies.extend(targets.into_iter().map(|target| {
                    let surface = match (delta.language(), &target) {
                        (Language::Rust, DependencyTarget::Resolved(file)) => {
                            lookup.rust_surface(file)
                        }
                        _ => None,
                    };
                    let target_range = rust_target_range(reference, surface);
                    reference
                        .dependency()
                        .clone()
                        .with_target(target)
                        .with_target_range(target_range)
                }));
            }
        }
        Some(Resolution {
            source: source.clone(),
            revision: delta.revision(),
            dependencies,
            inputs: ResolutionInputs {
                root: source.root(),
                observed: lookup.observed,
            },
        })
    }
}

struct Lookup<'a> {
    root: &'a RootIndex,
    observed: BTreeSet<Key>,
}

impl<'a> Lookup<'a> {
    fn resolve(
        &mut self,
        delta: &AnalysisDelta,
        reference: UnresolvedReference<'_>,
    ) -> Vec<DependencyTarget> {
        match delta.language() {
            Language::CSharp => csharp::resolve(self, reference),
            Language::Go => go::resolve(self, reference),
            Language::Rust => rust::resolve(self, delta, reference),
            Language::Python => python::resolve(self, delta, reference),
            Language::Markdown | Language::Shell => resources::relative(self, reference),
            Language::Html => resources::html(self, reference),
            Language::EcmaConfig => resources::config(self, reference),
            Language::TypeScript | Language::Tsx | Language::JavaScript => {
                if delta.exact_paths.contains(&reference.dependency().range()) {
                    resources::relative(self, reference)
                } else {
                    ecma::resolve(self, delta.language(), reference)
                }
            }
        }
    }

    fn file(&mut self, path: &str) -> Option<FileId> {
        self.observed.insert(Key::File(path.to_owned()));
        self.root.file(path).cloned()
    }

    fn config(&mut self, path: &str) -> Option<&'a Config> {
        self.observed.insert(Key::File(path.to_owned()));
        self.root.config(path)
    }

    fn namespace(&mut self, name: &str) -> impl Iterator<Item = &FileId> {
        self.observed.insert(Key::Namespace(name.to_owned()));
        self.root.namespace(name)
    }

    fn go_folder(&mut self, path: &str) -> impl Iterator<Item = &FileId> {
        self.observed.insert(Key::GoFolder(path.to_owned()));
        self.root.go_folder(path)
    }

    fn go_module(&mut self, name: &str) -> Option<&'a FileId> {
        self.observed.insert(Key::GoModule(name.to_owned()));
        self.root.go_module(name)
    }

    fn rust_item(&mut self, file: &FileId, name: &str) -> bool {
        let path = file.path().as_str();
        self.observed.insert(Key::RustOutline(path.to_owned()));
        self.root.rust_item(path, name)
    }

    fn rust_surface(&mut self, file: &FileId) -> Option<&'a Surface> {
        let path = file.path().as_str();
        self.observed.insert(Key::RustOutline(path.to_owned()));
        self.root.rust_surface(path)
    }
}

fn rust_target_range(
    reference: UnresolvedReference<'_>,
    surface: Option<&Surface>,
) -> Option<TextRange> {
    let surface = surface?;
    let mut segments = reference.specifier().rsplit("::");
    let name = segments.next()?.trim_start_matches("r#");
    if segments.next().is_some_and(|parent| {
        matches!(
            surface.items.get(parent.trim_start_matches("r#")),
            Some((Item::Associated, _))
        )
    }) {
        return None;
    }
    surface.ranges.get(name).copied()
}

fn target(file: Option<FileId>) -> Vec<DependencyTarget> {
    file.into_iter().map(DependencyTarget::Resolved).collect()
}
