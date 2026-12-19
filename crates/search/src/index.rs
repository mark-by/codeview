use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

mod change;
mod code;
mod path;
mod roots;
mod scan;

pub use code::{CodeMatch, LineNumber};
pub use path::{FolderId, PathId};
pub use scan::{CodeGroup, CodeResults, SearchProgress};

use codeview_model::{DocumentRevision, FileId, Location, RelativePath};
use codeview_source::{SourceChange, SourceFile, SourceSnapshot};

use self::{
    change::{PreparedChange, prepare_changes},
    code::IndexedContent,
    path::{PathRank, normalize_query, rank_path},
};
use crate::{SearchError, SearchOutcome};

/// Индекс актуальных source snapshots с точечным применением `SourceChange`.
#[derive(Debug, Default)]
pub struct SearchIndex {
    roots: roots::RootNames,
    tree_files: BTreeMap<FileId, String>,
    tree_folders: BTreeMap<FolderId, String>,
    files: BTreeMap<FileId, IndexedFile>,
    folders: BTreeMap<FolderId, FolderEntry>,
}

impl SearchIndex {
    /// Строит индекс из согласованного snapshot, включая родительские папки файлов.
    pub fn from_snapshot(snapshot: &SourceSnapshot) -> Self {
        Self::from_roots(snapshot, [])
    }

    /// Добавляет имена корней к путям, только если открыто несколько корней.
    pub fn from_roots<'a>(
        snapshot: &SourceSnapshot,
        roots: impl IntoIterator<Item = (codeview_model::RootId, &'a std::path::Path)>,
    ) -> Self {
        let mut index = Self {
            roots: roots::RootNames::new(roots),
            ..Self::default()
        };
        for file in snapshot.files() {
            index.upsert(file);
        }
        index
    }

    /// Дополняет поиск по пути без создания индексируемого текста.
    #[must_use]
    pub fn with_inventory(mut self, files: &BTreeMap<FileId, u64>) -> Self {
        self.tree_files.clear();
        self.tree_folders.clear();
        for id in files.keys() {
            self.tree_files
                .insert(id.clone(), self.roots.normalized(id.root(), id.path()));
            for folder in parent_folders(id) {
                self.tree_folders
                    .entry(folder.clone())
                    .or_insert_with(|| self.roots.normalized(folder.root(), folder.path()));
            }
        }
        self
    }

    /// У пути нет представления в графе кода.
    pub fn tree_only(&self, id: &PathId) -> bool {
        match id {
            PathId::File(id) => !self.files.contains_key(id),
            PathId::Folder(id) => !self.folders.contains_key(id),
        }
    }

    /// Применяет только последнее изменение каждого файла из финального snapshot.
    ///
    /// Перед мутацией индекса проверяются identity и ревизии всех добавлений и обновлений.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку при отсутствии изменённого файла, несогласованном snapshot
    /// или неподдерживаемом новом виде `SourceChangeKind`.
    pub fn apply_changes(
        &mut self,
        snapshot: &SourceSnapshot,
        changes: &[SourceChange],
    ) -> Result<(), SearchError> {
        for change in prepare_changes(snapshot, changes)? {
            match change {
                PreparedChange::Upsert(file) => self.upsert(file),
                PreparedChange::Remove(id) => self.remove(&id),
            }
        }
        Ok(())
    }

    fn file_paths(&self) -> impl Iterator<Item = (&FileId, &String)> {
        self.files
            .iter()
            .map(|(id, file)| (id, &file.normalized_path))
            .chain(
                self.tree_files
                    .iter()
                    .filter(|(id, _)| !self.files.contains_key(*id)),
            )
    }

    fn folder_paths(&self) -> impl Iterator<Item = (&FolderId, &String)> {
        self.folders
            .iter()
            .map(|(id, folder)| (id, &folder.normalized_path))
            .chain(
                self.tree_folders
                    .iter()
                    .filter(|(id, _)| !self.folders.contains_key(*id)),
            )
    }

    /// Перечисляет файлы и папки с нормализованными путями, включая дерево без повторов.
    pub fn paths(&self) -> impl Iterator<Item = (PathId, &str)> + '_ {
        let files = self
            .file_paths()
            .map(|(id, path)| (PathId::File(id.clone()), path.as_str()));
        let folders = self
            .folder_paths()
            .map(|(id, path)| (PathId::Folder(id.clone()), path.as_str()));
        files.chain(folders)
    }

    /// Ищет файлы и папки без учёта регистра, включая подстроки частичных путей.
    ///
    /// Ранжирование: точное имя, префикс имени, подстрока имени, подстрока пути.
    /// Равные ранги упорядочиваются по нормализованному пути и стабильной identity.
    pub fn find_paths(&self, query: &str) -> SearchOutcome<PathId> {
        if query.is_empty() {
            return SearchOutcome::EmptyQuery;
        }
        let query = normalize_query(query);
        let files = self.file_paths().filter_map(|(id, path)| {
            rank_path(path, &query).map(|rank| RankedPath {
                id: PathId::File(id.clone()),
                normalized_path: path,
                rank,
            })
        });
        let folders = self.folder_paths().filter_map(|(id, path)| {
            rank_path(path, &query).map(|rank| RankedPath {
                id: PathId::Folder(id.clone()),
                normalized_path: path,
                rank,
            })
        });
        let mut matches: Vec<_> = files.chain(folders).collect();
        matches.sort_by(|left, right| {
            left.rank
                .cmp(&right.rank)
                .then_with(|| left.normalized_path.cmp(right.normalized_path))
                .then_with(|| left.id.cmp(&right.id))
        });
        SearchOutcome::from_matches(matches.into_iter().map(|item| item.id).collect())
    }

    /// Ищет регистрозависимый literal только в указанных отображаемых файлах.
    ///
    /// Неизвестные, не-UTF-8 и превышающие диапазон `ByteOffset` файлы пропускаются.
    /// Результаты упорядочены по `FileId`, затем по началу байтового диапазона.
    pub fn find_in_code(
        &self,
        query: &str,
        displayed_files: &BTreeSet<FileId>,
    ) -> SearchOutcome<CodeMatch> {
        if query.is_empty() {
            return SearchOutcome::EmptyQuery;
        }
        let mut matches = Vec::new();
        for id in displayed_files {
            let Some(file) = self.files.get(id) else {
                continue;
            };
            if let Some(text) = file.content.text() {
                matches.extend(text.search(id, query));
            }
        }
        SearchOutcome::from_matches(matches)
    }

    /// Ищет регистрозависимый literal в одном выбранном файле.
    ///
    /// # Errors
    ///
    /// Возвращает `UnknownFile`, `NonUtf8` или `FileTooLarge` для выбранного файла.
    pub fn find_in_file(
        &self,
        query: &str,
        file: &FileId,
    ) -> Result<SearchOutcome<CodeMatch>, SearchError> {
        if query.is_empty() {
            return Ok(SearchOutcome::EmptyQuery);
        }
        let indexed = self
            .files
            .get(file)
            .ok_or_else(|| SearchError::UnknownFile(file.clone()))?;
        indexed
            .content
            .search(file, query)
            .map(SearchOutcome::from_matches)
    }

    /// Возвращает общий буфер текущей ревизии, если текст файла входит в индекс.
    pub fn document(&self, file: &FileId) -> Option<Arc<str>> {
        let text = self.files.get(file)?.content.text()?;
        Some(Arc::clone(&text.text))
    }

    /// Возвращает номер строки для диапазона в актуальном snapshot файла.
    pub fn line_number(&self, location: &Location) -> Option<crate::LineNumber> {
        let file = self.files.get(location.file())?;
        file.content.text()?.line_number(location.range())
    }

    fn upsert(&mut self, file: &SourceFile) {
        let id = file.metadata().id();
        if self
            .files
            .get(id)
            .is_some_and(|current| current.revision == file.revision())
        {
            return;
        }
        let indexed = IndexedFile {
            revision: file.revision(),
            normalized_path: self.roots.normalized(id.root(), id.path()),
            content: IndexedContent::from_source(file),
        };
        let previous = self.files.insert(id.clone(), indexed);
        if previous.is_none() {
            self.update_folders(id, FolderUpdate::Add);
        }
    }

    fn remove(&mut self, id: &FileId) {
        if self.files.remove(id).is_some() {
            self.update_folders(id, FolderUpdate::Remove);
        }
    }

    fn update_folders(&mut self, file: &FileId, update: FolderUpdate) {
        for folder in parent_folders(file) {
            match update {
                FolderUpdate::Add => {
                    let entry =
                        self.folders
                            .entry(folder)
                            .or_insert_with_key(|folder| FolderEntry {
                                normalized_path: self
                                    .roots
                                    .normalized(folder.root(), folder.path()),
                                file_count: 0,
                            });
                    #[expect(
                        clippy::expect_used,
                        reason = "счётчик не может превысить число представимых файлов"
                    )]
                    {
                        entry.file_count = entry
                            .file_count
                            .checked_add(1)
                            .expect("счётчик файлов папки не должен переполняться");
                    }
                }
                FolderUpdate::Remove => {
                    #[expect(
                        clippy::expect_used,
                        reason = "каждый индексированный файл имеет все parent folders"
                    )]
                    let entry = self
                        .folders
                        .get_mut(&folder)
                        .expect("родительская папка должна быть проиндексирована");
                    #[expect(
                        clippy::expect_used,
                        reason = "удаление файла выполняется не чаще его добавления"
                    )]
                    {
                        entry.file_count = entry
                            .file_count
                            .checked_sub(1)
                            .expect("счётчик файлов папки не должен становиться отрицательным");
                    }
                    if entry.file_count == 0 {
                        self.folders.remove(&folder);
                    }
                }
            }
        }
    }
}

#[derive(Debug)]
struct IndexedFile {
    revision: DocumentRevision,
    normalized_path: String,
    content: IndexedContent,
}

#[derive(Debug)]
struct FolderEntry {
    normalized_path: String,
    file_count: usize,
}

#[derive(Debug, Clone, Copy)]
enum FolderUpdate {
    Add,
    Remove,
}

struct RankedPath<'a> {
    id: PathId,
    normalized_path: &'a str,
    rank: PathRank,
}

fn parent_folders(file: &FileId) -> Vec<FolderId> {
    let mut prefix = file.path().as_str();
    let mut folders = Vec::new();
    while let Some((parent, _)) = prefix.rsplit_once('/') {
        #[expect(
            clippy::expect_used,
            reason = "родитель валидного RelativePath сохраняет его инварианты"
        )]
        let path = RelativePath::new(parent).expect("родительский путь должен быть валидным");
        folders.push(FolderId::new(file.root(), path));
        prefix = parent;
    }
    folders
}
