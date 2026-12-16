use codeview_model::{FileId, RelativePath, RootId};

/// Дисковый размер файла или суммарный размер потомков папки.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ByteSize(u64);

impl ByteSize {
    /// Задаёт размер в байтах.
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Возвращает число байтов.
    pub const fn get(self) -> u64 {
        self.0
    }

    pub(super) const fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }
}

/// Идентификатор записи: исходный файл и назначенный анализатором ключ в файле.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct EdgeId {
    source: FileId,
    local: u32,
}

impl EdgeId {
    /// Создаёт идентификатор независимо от цели, разрешения и порядка в пакете.
    pub const fn new(source: FileId, local: u32) -> Self {
        Self { source, local }
    }

    /// Возвращает файл, в котором записана зависимость.
    pub const fn source(&self) -> &FileId {
        &self.source
    }

    /// Возвращает ключ записи внутри файла.
    pub const fn local(&self) -> u32 {
        self.local
    }
}

/// Идентификатор папки относительно конкретного корня.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FolderId {
    root: RootId,
    path: RelativePath,
}

impl FolderId {
    /// Создаёт идентификатор папки внутри корня.
    pub const fn new(root: RootId, path: RelativePath) -> Self {
        Self { root, path }
    }

    /// Возвращает корень папки.
    pub const fn root(&self) -> RootId {
        self.root
    }

    /// Возвращает путь папки.
    pub const fn path(&self) -> &RelativePath {
        &self.path
    }

    /// Возвращает непосредственного родителя, если он не является самим корнем.
    pub fn parent(&self) -> Option<Self> {
        Self::ancestors(self.root, &self.path).next_back()
    }

    pub(crate) fn ancestors(
        root: RootId,
        path: &RelativePath,
    ) -> impl DoubleEndedIterator<Item = Self> + '_ {
        path.as_str()
            .match_indices('/')
            .filter_map(move |(end, _)| {
                let prefix = path.as_str().get(..end)?;
                // Префикс нормализованного пути до разделителя сам является путём.
                #[expect(
                    clippy::expect_used,
                    reason = "Префикс нормализованного пути до разделителя корректен"
                )]
                let relative = prefix.parse().expect("нормализованный префикс");
                Some(Self::new(root, relative))
            })
    }
}

/// Видимая сущность с независимыми пространствами идентификаторов.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum NodeId {
    /// Файл.
    File(FileId),
    /// Папка.
    Folder(FolderId),
}

impl NodeId {
    /// Возвращает корень узла.
    pub const fn root(&self) -> RootId {
        match self {
            Self::File(file) => file.root(),
            Self::Folder(folder) => folder.root(),
        }
    }

    /// Возвращает путь узла относительно его корня.
    pub const fn path(&self) -> &RelativePath {
        match self {
            Self::File(file) => file.path(),
            Self::Folder(folder) => folder.path(),
        }
    }

    /// Возвращает идентификатор файла по ссылке.
    ///
    /// # Errors
    /// Для папки возвращает ссылку на её идентификатор.
    pub const fn try_file(&self) -> Result<&FileId, &FolderId> {
        match self {
            Self::File(file) => Ok(file),
            Self::Folder(folder) => Err(folder),
        }
    }

    /// Возвращает файл для операций над карточками файлов.
    pub fn file(&self) -> Option<&FileId> {
        self.try_file().ok()
    }

    /// Возвращает папку для операций над группами узлов.
    pub fn folder(&self) -> Option<&FolderId> {
        self.try_file().err()
    }

    /// Извлекает идентификатор файла без копирования.
    ///
    /// # Errors
    /// Для папки возвращает её идентификатор.
    pub fn into_file(self) -> Result<FileId, FolderId> {
        match self {
            Self::File(file) => Ok(file),
            Self::Folder(folder) => Err(folder),
        }
    }

    /// Возвращает непосредственную папку узла, если узел не лежит в корне.
    pub fn parent(&self) -> Option<FolderId> {
        match self {
            Self::File(file) => FolderId::ancestors(file.root(), file.path()).next_back(),
            Self::Folder(folder) => folder.parent(),
        }
    }
}
