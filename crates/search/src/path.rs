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

pub(super) fn normalize_query(query: &str) -> String {
    query.replace('\\', "/").to_lowercase()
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
