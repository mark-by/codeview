use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use codeview_model::RootId;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use super::{
    WorkspaceView,
    roots::{Record, StoredRoots},
};
use crate::{
    ExpansionState, FileTreeState, PersistenceError, RootOptions, StorageKind, WorkspaceRoot,
    WorkspaceSettings,
};

const VERSION: u32 = 1;
const MAX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkspaceFile {
    version: u32,
    roots: Vec<FileRoot>,
    view: FileView,
}

#[derive(Serialize, Deserialize)]
struct FileView {
    #[serde(skip_serializing)]
    skip_gitignore: Option<bool>,
    // В версии 1 раскрытие основного проекта находится в view.
    expansion: Option<ExpansionState>,
    #[serde(flatten)]
    common: WorkspaceView,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRoot {
    id: RootId,
    path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expansion: Option<ExpansionState>,
    #[serde(default)]
    file_tree: FileTreeState,
    #[serde(default)]
    options: RootOptions,
}

impl FileRoot {
    fn from_record(record: &Record, directory: &Path) -> Result<Self, PersistenceError> {
        let absolute = record.root.path().canonicalize()?;
        let path = match absolute.strip_prefix(directory) {
            Ok(relative) if relative.as_os_str().is_empty() => PathBuf::from("."),
            Ok(relative) => relative.to_owned(),
            Err(_) => absolute,
        };
        Ok(Self {
            id: record.root.id(),
            path,
            expansion: record.expansion.clone(),
            file_tree: record.file_tree.clone(),
            options: record.options.clone(),
        })
    }

    fn resolve(self, directory: &Path) -> Result<Record, PersistenceError> {
        if self.path.as_os_str().is_empty() {
            return Err(PersistenceError::WorkspaceData("пустой путь корня"));
        }
        let absolute = directory.join(self.path).canonicalize()?;
        let root = WorkspaceRoot::new(self.id, absolute)
            .map_err(|_| PersistenceError::WorkspaceData("недопустимый путь корня"))?;
        Ok(Record {
            root,
            expansion: self.expansion,
            file_tree: self.file_tree,
            options: self.options,
        })
    }
}

fn parent(path: &Path) -> Result<PathBuf, PersistenceError> {
    let absolute = std::path::absolute(path)?;
    let directory = absolute
        .parent()
        .ok_or(PersistenceError::WorkspaceData("нет имени файла"))?;
    Ok(directory.canonicalize()?)
}

const fn check_size(size: u64) -> Result<(), PersistenceError> {
    if size > MAX_BYTES {
        return Err(PersistenceError::WorkspaceData(
            "файл рабочей области превышает 16 МиБ",
        ));
    }
    Ok(())
}

impl WorkspaceSettings {
    /// Читает локальную рабочую область. Относительные пути отсчитывает от файла.
    ///
    /// # Errors
    /// Возвращает ошибку чтения, формата или доступа к папкам проектов.
    pub fn load_file(path: &Path) -> Result<Self, PersistenceError> {
        if !path.metadata()?.is_file() {
            return Err(PersistenceError::WorkspaceData("ожидался обычный файл"));
        }
        let input = File::open(path)?;
        check_size(input.metadata()?.len())?;
        let mut bytes = Vec::new();
        input.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        check_size(bytes.len() as u64)?;
        let file: WorkspaceFile =
            serde_json::from_slice(&bytes).map_err(PersistenceError::InvalidWorkspace)?;
        if file.version != VERSION {
            return Err(PersistenceError::UnsupportedSchema {
                kind: StorageKind::Workspace,
                found: file.version,
                expected: VERSION,
            });
        }
        let directory = parent(path)?;
        let mut records = file.roots.into_iter().map(|root| root.resolve(&directory));
        let mut primary = records
            .next()
            .ok_or(PersistenceError::WorkspaceData("нет корней"))??;
        primary.expansion = primary.expansion.or(file.view.expansion);
        let roots = StoredRoots {
            skip_gitignore: file.view.skip_gitignore,
            primary,
            additional_roots: records.collect::<Result<_, _>>()?,
        };
        Ok(Self {
            roots: roots.try_into()?,
            view: file.view.common,
        })
    }

    /// Атомарно сохраняет рабочую область. Для вложенных папок использует относительные пути.
    ///
    /// # Errors
    /// Возвращает ошибку доступа, проверки данных или записи файла.
    pub fn save_file(&self, path: &Path) -> Result<(), PersistenceError> {
        self.validate_roots()?;
        let directory = parent(path)?;
        let mut roots = self
            .roots
            .records()
            .map(|record| FileRoot::from_record(record, &directory))
            .collect::<Result<Vec<_>, _>>()?;
        let expansion = roots.first_mut().and_then(|root| root.expansion.take());
        let file = WorkspaceFile {
            version: VERSION,
            roots,
            view: FileView {
                skip_gitignore: None,
                expansion,
                common: self.view.clone(),
            },
        };
        let encoded =
            serde_json::to_vec_pretty(&file).map_err(|source| PersistenceError::Encode {
                kind: StorageKind::Workspace,
                source,
            })?;
        check_size(encoded.len() as u64)?;
        let mut temporary = NamedTempFile::new_in(directory)?;
        temporary.write_all(&encoded)?;
        temporary.as_file().sync_all()?;
        temporary.persist(path).map_err(|error| error.error)?;
        Ok(())
    }
}
