use std::fmt;

use codeview_model::{DocumentRevision, FileId};
use codeview_persistence::NoteFragments;
use codeview_workspace::RevisionSnapshot;

pub(in crate::app) type Files = (Vec<FileId>, Vec<NoteFragments>);

#[derive(Debug)]
pub(in crate::app) enum Error {
    MissingVersion,
    InvalidRange,
    UnknownSymbol,
    AmbiguousSymbol,
    DuplicateFile,
    Stale,
    NoteNotFound,
    WorkspaceUnavailable,
    NoFiles,
}

impl Error {
    pub(in crate::app) const fn message(&self) -> &'static str {
        match self {
            Self::MissingVersion => "Укажите версию из read_file для файла с фрагментами.",
            Self::InvalidRange => "Укажите диапазон внутри файла. Номера строк начинаются с 1.",
            Self::UnknownSymbol => "Функция или метод с таким именем не найдены в файле.",
            Self::AmbiguousSymbol => {
                "В файле несколько функций или методов с таким именем. Укажите строки."
            }
            Self::DuplicateFile => "Укажите файл с фрагментами один раз.",
            Self::Stale => "Фрагменты заметки устарели. Прочитайте файл и обновите фрагменты.",
            Self::NoteNotFound => "Заметка не найдена.",
            Self::WorkspaceUnavailable => "Подождите, пока рабочая область обновится.",
            Self::NoFiles => "Файлы заметки недоступны.",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message())
    }
}

pub(in crate::app) fn check_revisions(
    snapshot: &RevisionSnapshot,
    fragments: &[NoteFragments],
) -> Result<(), Error> {
    for fragments in fragments {
        let current = snapshot
            .source()
            .get_file(fragments.file())
            .filter(|file| file.text().is_ok())
            .map(codeview_source::SourceFile::revision);
        if current != Some(fragments.revision()) {
            return Err(Error::Stale);
        }
    }
    Ok(())
}

pub(in crate::app) fn version(revision: DocumentRevision) -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    STANDARD.encode(revision.content_hash().as_bytes())
}
