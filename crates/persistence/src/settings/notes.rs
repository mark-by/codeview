use std::{
    collections::BTreeSet,
    fmt,
    str::FromStr,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use codeview_model::FileId;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::WorkspaceSettings;
use crate::PersistenceError;

mod fragments;
pub use fragments::NoteFragments;

const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_TITLE_BYTES: usize = 1024;
const MAX_AGENT_BYTES: usize = 256;

/// Постоянный идентификатор заметки в рабочей области.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NoteId(Uuid);

impl fmt::Display for NoteId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl FromStr for NoteId {
    type Err = uuid::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value.parse().map(Self)
    }
}

/// Автор заметки. Права на операции проверяет вызывающая сторона.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum NoteSource {
    /// Пользователь рабочей области.
    Human,
    /// Агент с указанным именем.
    Agent(String),
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<FileId>")]
struct NoteFiles(Arc<[FileId]>);

impl From<Vec<FileId>> for NoteFiles {
    fn from(mut files: Vec<FileId>) -> Self {
        files.sort_unstable();
        files.dedup();
        Self(files.into())
    }
}

/// Заметка хранит ссылки в Markdown отдельно от файлов для показа на холсте.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    id: NoteId,
    title: String,
    body: Arc<str>,
    #[serde(default)]
    files: NoteFiles,
    #[serde(default, skip_serializing_if = "<[NoteFragments]>::is_empty")]
    fragments: Arc<[NoteFragments]>,
    source: NoteSource,
    trashed: bool,
    created_at: i64,
}

impl Note {
    /// Идентификатор не меняется при правке и восстановлении.
    pub const fn id(&self) -> NoteId {
        self.id
    }

    /// Заголовок пользовательской заметки может быть пустым.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Исходный Markdown со ссылками на код.
    pub fn body(&self) -> &str {
        &self.body
    }

    /// Файлы для показа на холсте. Ссылки в Markdown не меняют этот список.
    pub fn files(&self) -> &[FileId] {
        &self.files.0
    }

    /// Файлы, которые нельзя показывать без проверки сохранённой ревизии.
    pub fn fragments(&self) -> &[NoteFragments] {
        &self.fragments
    }

    /// Автор при создании заметки.
    pub const fn source(&self) -> &NoteSource {
        &self.source
    }

    /// Показывает, находится ли заметка в корзине.
    pub const fn trashed(&self) -> bool {
        self.trashed
    }

    /// Время создания в секундах с начала эпохи Unix.
    pub const fn created_at(&self) -> i64 {
        self.created_at
    }
}

fn validate(source: &NoteSource, title: &str, body: &str) -> Result<(), PersistenceError> {
    if body.len() > MAX_BODY_BYTES || body.trim().is_empty() {
        return Err(PersistenceError::WorkspaceData(
            "текст заметки пуст или превышает 64 КиБ",
        ));
    }
    if title.len() > MAX_TITLE_BYTES {
        return Err(PersistenceError::WorkspaceData(
            "заголовок заметки превышает 1 КиБ",
        ));
    }
    if let NoteSource::Agent(name) = source {
        if name.len() > MAX_AGENT_BYTES || name.trim().is_empty() {
            return Err(PersistenceError::WorkspaceData(
                "имя агента пусто или превышает 256 байт",
            ));
        }
        if title.trim().is_empty() {
            return Err(PersistenceError::WorkspaceData(
                "нет заголовка заметки агента",
            ));
        }
    }
    Ok(())
}

fn validate_fragments(
    files: &[FileId],
    fragments: &[NoteFragments],
) -> Result<(), PersistenceError> {
    let mut seen = BTreeSet::new();
    for fragments in fragments {
        let file = fragments.file();
        if files.binary_search(file).is_err() || !seen.insert(file) {
            return Err(PersistenceError::WorkspaceData(
                "файл фрагмента отсутствует в списке заметки или указан дважды",
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Note>")]
pub(super) struct Notes(Vec<Note>);

impl TryFrom<Vec<Note>> for Notes {
    type Error = PersistenceError;

    fn try_from(notes: Vec<Note>) -> Result<Self, Self::Error> {
        let mut ids = BTreeSet::new();
        for note in &notes {
            validate(note.source(), note.title(), note.body())?;
            validate_fragments(note.files(), note.fragments())?;
            if !ids.insert(note.id()) {
                return Err(PersistenceError::WorkspaceData(
                    "повтор идентификатора заметки",
                ));
            }
        }
        Ok(Self(notes))
    }
}

impl WorkspaceSettings {
    /// Возвращает все заметки, включая корзину, от новых к старым.
    pub fn notes(&self) -> &[Note] {
        &self.view.notes.0
    }

    fn notes_mut(&mut self) -> &mut Vec<Note> {
        &mut Arc::make_mut(&mut self.view.notes).0
    }

    fn note_mut(&mut self, id: NoteId) -> Result<&mut Note, PersistenceError> {
        self.notes_mut()
            .iter_mut()
            .find(|note| note.id == id)
            .ok_or(PersistenceError::WorkspaceData("заметка не найдена"))
    }

    /// Добавляет заметку с заголовком и текстом в Markdown.
    ///
    /// # Errors
    /// Отклоняет неверные данные заметки или недоступное время создания.
    pub fn add_note(
        &mut self,
        source: NoteSource,
        (title, body): (String, String),
    ) -> Result<NoteId, PersistenceError> {
        validate(&source, &title, &body)?;
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| PersistenceError::WorkspaceData("системное время до эпохи Unix"))?;
        let created_at = i64::try_from(elapsed.as_secs())
            .map_err(|_| PersistenceError::WorkspaceData("время создания вне диапазона"))?;
        let id = NoteId(Uuid::now_v7());
        let note = Note {
            id,
            title,
            body: body.into(),
            files: NoteFiles::default(),
            fragments: Arc::default(),
            source,
            trashed: false,
            created_at,
        };
        self.notes_mut().insert(0, note);
        Ok(id)
    }

    /// Заменяет заголовок и текст без изменения порядка заметок.
    ///
    /// # Errors
    /// Отклоняет неизвестный идентификатор и недопустимое содержимое.
    pub fn update_note(
        &mut self,
        id: NoteId,
        (title, body): (String, String),
    ) -> Result<(), PersistenceError> {
        let note = self.note_mut(id)?;
        validate(note.source(), &title, &body)?;
        note.title = title;
        note.body = body.into();
        Ok(())
    }

    /// Заменяет набор файлов заметки. Пустой список снимает привязку.
    ///
    /// # Errors
    /// Отклоняет неизвестную заметку или корень вне рабочей области.
    pub fn set_note_files(
        &mut self,
        id: NoteId,
        files: Vec<FileId>,
    ) -> Result<(), PersistenceError> {
        self.set_note_projection(id, (files, Vec::new()))
    }

    /// Заменяет список файлов и выбранные фрагменты. Остальные файлы показывает целиком.
    ///
    /// # Errors
    /// Отклоняет неизвестную заметку, корень вне рабочей области и неверную привязку фрагментов.
    pub fn set_note_projection(
        &mut self,
        id: NoteId,
        (files, fragments): (Vec<FileId>, Vec<NoteFragments>),
    ) -> Result<(), PersistenceError> {
        for file in &files {
            if !self.roots().iter().any(|root| root.id() == file.root()) {
                return Err(PersistenceError::WorkspaceData(
                    "корень файла заметки не входит в рабочую область",
                ));
            }
        }
        let files = NoteFiles::from(files);
        validate_fragments(&files.0, &fragments)?;
        let note = self.note_mut(id)?;
        note.files = files;
        note.fragments = fragments.into();
        Ok(())
    }

    /// Перемещает заметку в корзину.
    ///
    /// # Errors
    /// Возвращает ошибку, если заметки нет.
    pub fn trash_note(&mut self, id: NoteId) -> Result<(), PersistenceError> {
        self.note_mut(id)?.trashed = true;
        Ok(())
    }

    /// Возвращает заметку из корзины.
    ///
    /// # Errors
    /// Возвращает ошибку, если заметки нет.
    pub fn restore_note(&mut self, id: NoteId) -> Result<(), PersistenceError> {
        self.note_mut(id)?.trashed = false;
        Ok(())
    }

    /// Перемещает все заметки в корзину без удаления содержимого.
    pub fn trash_all_notes(&mut self) {
        for note in self.notes_mut() {
            note.trashed = true;
        }
    }
}
