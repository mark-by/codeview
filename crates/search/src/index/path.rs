use codeview_model::{FileId, RelativePath, RootId};

/// Стабильная identity папки: корень workspace и нормализованный относительный путь.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FolderId {
    root: RootId,
    path: RelativePath,
}

impl FolderId {
    /// Создаёт identity папки из доменных компонентов без filesystem I/O.
    pub const fn new(root: RootId, path: RelativePath) -> Self {
        Self { root, path }
    }

    /// Возвращает корень, которому принадлежит папка.
    pub const fn root(&self) -> RootId {
        self.root
    }

    /// Возвращает нормализованный относительный путь папки.
    pub const fn path(&self) -> &RelativePath {
        &self.path
    }

    pub(super) fn from_parent(root: RootId, parent: &str) -> Self {
        #[expect(
            clippy::expect_used,
            reason = "родитель валидного RelativePath сохраняет его инварианты"
        )]
        let path = RelativePath::new(parent).expect("родительский путь должен быть валидным");
        Self::new(root, path)
    }
}

/// Типизированная identity результата навигации по файлам и папкам.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum PathId {
    /// Файл использует доменную identity `codeview-model`.
    File(FileId),
    /// Папка использует стабильную доменную identity поискового индекса.
    Folder(FolderId),
}

impl PathId {
    /// Возвращает корень независимо от вида результата.
    pub const fn root(&self) -> RootId {
        match self {
            Self::File(file) => file.root(),
            Self::Folder(folder) => folder.root(),
        }
    }

    /// Возвращает нормализованный относительный путь результата.
    pub const fn path(&self) -> &RelativePath {
        match self {
            Self::File(file) => file.path(),
            Self::Folder(folder) => folder.path(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum PathRank {
    ExactName,
    NamePrefix,
    NameSubstring,
    PathSubstring,
}

pub(super) fn parent_paths(path: &RelativePath) -> impl Iterator<Item = &str> {
    fn parent(path: &str) -> Option<&str> {
        path.rsplit_once('/').map(|(prefix, _)| prefix)
    }
    std::iter::successors(parent(path.as_str()), |path| parent(path))
}

pub(super) fn normalize_query(query: &str) -> String {
    if query.contains('\\') {
        query.replace('\\', "/").to_lowercase()
    } else {
        query.to_lowercase()
    }
}

pub(super) fn rank_path(path: &str, query: &str) -> Option<PathRank> {
    let name = path.rsplit_once('/').map_or(path, |(_, name)| name);
    if name == query {
        Some(PathRank::ExactName)
    } else if name.starts_with(query) {
        Some(PathRank::NamePrefix)
    } else if name.contains(query) {
        Some(PathRank::NameSubstring)
    } else if path.contains(query) {
        Some(PathRank::PathSubstring)
    } else {
        None
    }
}
