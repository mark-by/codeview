use serde::{Deserialize, Serialize};

/// Монотонный номер derived-поколения внутри одного cache key.
#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Generation(u64);

impl Generation {
    /// Начальное поколение отсутствует в хранилище.
    pub const INITIAL: Self = Self(0);

    /// Восстанавливает номер из сохранённого значения.
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Возвращает числовой номер поколения.
    pub const fn get(self) -> u64 {
        self.0
    }

    pub(crate) fn checked_next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// Статус доверия к восстановленным derived-данным.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CacheVerification {
    /// Требуется фоновая metadata reconciliation перед признанием актуальности.
    Unverified,
}

/// Десериализованное derived-поколение, ещё не подтверждённое filesystem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedGeneration<T> {
    generation: Generation,
    value: T,
}

impl<T> CachedGeneration<T> {
    pub(crate) const fn new(generation: Generation, value: T) -> Self {
        Self { generation, value }
    }

    /// Возвращает монотонный номер поколения.
    pub const fn generation(&self) -> Generation {
        self.generation
    }

    /// Возвращает восстановленное значение.
    pub const fn value(&self) -> &T {
        &self.value
    }

    /// Возвращает значение, освобождая владение от обёртки поколения.
    pub fn into_value(self) -> T {
        self.value
    }

    /// Возвращает обязательный начальный статус проверки.
    pub const fn verification(&self) -> CacheVerification {
        CacheVerification::Unverified
    }
}
