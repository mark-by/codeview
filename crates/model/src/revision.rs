use serde::{Deserialize, Serialize};

/// Подтверждённый хэш содержимого документа или cache entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ContentHash([u8; 32]);

impl ContentHash {
    /// Создаёт значение из 32 байтов BLAKE3-хэша.
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Возвращает байты хэша без дополнительного вычисления.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Ревизия содержимого документа, независимая от его пути и identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DocumentRevision(ContentHash);

impl DocumentRevision {
    /// Вычисляет ревизию непосредственно из содержимого документа.
    pub fn from_content(content: &[u8]) -> Self {
        Self(ContentHash::from_bytes(*blake3::hash(content).as_bytes()))
    }

    /// Восстанавливает ревизию из ранее подтверждённого хэша.
    pub const fn from_hash(hash: ContentHash) -> Self {
        Self(hash)
    }

    /// Возвращает хэш содержимого для cache keys и сравнения поколений.
    pub const fn content_hash(&self) -> ContentHash {
        self.0
    }
}

macro_rules! monotonic_revision {
    ($name:ident, $summary:literal) => {
        #[doc = $summary]
        #[derive(
            Debug,
            Default,
            Clone,
            Copy,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            Serialize,
            Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(u64);

        impl $name {
            /// Начальная ревизия соответствующего состояния.
            pub const INITIAL: Self = Self(0);

            /// Восстанавливает ревизию из сохранённого номера.
            pub const fn new(value: u64) -> Self {
                Self(value)
            }

            /// Возвращает номер ревизии.
            pub const fn get(self) -> u64 {
                self.0
            }

            /// Возвращает следующую ревизию или `None` при исчерпании диапазона.
            pub const fn checked_next(self) -> Option<Self> {
                match self.0.checked_add(1) {
                    Some(value) => Some(Self(value)),
                    None => None,
                }
            }
        }
    };
}

monotonic_revision!(RootRevision, "Монотонная ревизия состава и входов корня.");
monotonic_revision!(
    GraphRevision,
    "Монотонная ревизия исходного dependency graph."
);
monotonic_revision!(LayoutRevision, "Монотонная ревизия вычисленной геометрии.");
