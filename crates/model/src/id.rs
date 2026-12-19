use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::RelativePath;

macro_rules! uuid_id {
    ($name:ident, $summary:literal) => {
        #[doc = $summary]
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            /// Создаёт новый идентификатор на основе UUID v7.
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }

            /// Восстанавливает идентификатор из сохранённого UUID.
            pub const fn from_uuid(value: Uuid) -> Self {
                Self(value)
            }

            /// Возвращает UUID для сериализации и внешних адаптеров.
            pub const fn as_uuid(&self) -> &Uuid {
                &self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }
    };
}

uuid_id!(RootId, "Сохраняемый идентификатор корня workspace.");
uuid_id!(QueryId, "Идентификатор поискового или символьного запроса.");
uuid_id!(OperationId, "Идентификатор фоновой операции workspace.");

/// Стабильная identity файла: корень и нормализованный относительный путь.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FileId {
    root: RootId,
    path: RelativePath,
}

impl FileId {
    /// Создаёт идентификатор файла внутри указанного корня.
    pub const fn new(root: RootId, path: RelativePath) -> Self {
        Self { root, path }
    }

    /// Возвращает корень, которому принадлежит файл.
    pub const fn root(&self) -> RootId {
        self.root
    }

    /// Возвращает нормализованный относительный путь файла.
    pub const fn path(&self) -> &RelativePath {
        &self.path
    }
}

/// Сторона сравнения, на которой выбран символ.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SymbolSide {
    /// Текущий исходник.
    #[default]
    Current,
    /// Базовый исходник.
    Base,
}

/// Стабильный идентификатор символа: файл, путь объявления и сторона сравнения.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "SymbolIdParts")]
pub struct SymbolId {
    file: FileId,
    path: Box<[String]>,
    side: SymbolSide,
}

#[derive(Deserialize)]
struct SymbolIdParts {
    file: FileId,
    path: Vec<String>,
    #[serde(default)]
    side: SymbolSide,
}

impl TryFrom<SymbolIdParts> for SymbolId {
    type Error = EmptySymbolPath;

    fn try_from(parts: SymbolIdParts) -> Result<Self, Self::Error> {
        Ok(Self::new(parts.file, parts.path)?.with_side(parts.side))
    }
}

impl SymbolId {
    /// Создаёт идентификатор символа из пути вложенных объявлений.
    ///
    /// # Errors
    ///
    /// Возвращает [`EmptySymbolPath`], если путь объявления пуст.
    pub fn new(file: FileId, path: Vec<String>) -> Result<Self, EmptySymbolPath> {
        if path.is_empty() {
            return Err(EmptySymbolPath);
        }
        Ok(Self {
            file,
            path: path.into_boxed_slice(),
            side: SymbolSide::Current,
        })
    }

    /// Задаёт сторону сравнения без изменения пути объявления.
    #[must_use]
    pub const fn with_side(mut self, side: SymbolSide) -> Self {
        self.side = side;
        self
    }

    /// Возвращает сторону сравнения, на которой выбран символ.
    pub const fn side(&self) -> SymbolSide {
        self.side
    }

    /// Возвращает файл, содержащий объявление символа.
    pub const fn file(&self) -> &FileId {
        &self.file
    }

    /// Возвращает иерархический путь объявления символа.
    pub fn path(&self) -> &[String] {
        &self.path
    }
}

/// Пустой путь не позволяет отличить символ от содержащего его файла.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("symbol path must contain at least one segment")]
#[non_exhaustive]
pub struct EmptySymbolPath;
