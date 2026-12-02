use codeview_model::{ContentHash, RootId};
use serde::{Deserialize, Serialize};

/// Версии всех алгоритмов, влияющих на содержимое derived cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AnalysisFingerprints {
    schema: u32,
    grammar: u32,
    extraction: u32,
    resolver: u32,
}

macro_rules! fingerprint_reader {
    ($name:ident, $field:ident, $summary:literal) => {
        #[doc = $summary]
        pub const fn $name(self) -> u32 {
            self.$field
        }
    };
}

macro_rules! fingerprint_builder {
    ($name:ident, $field:ident, $summary:literal) => {
        #[doc = $summary]
        #[must_use]
        pub const fn $name(mut self, $field: u32) -> Self {
            self.$field = $field;
            self
        }
    };
}

impl AnalysisFingerprints {
    /// Создаёт базовые версии формата и грамматики.
    pub const fn new(schema: u32, grammar: u32) -> Self {
        Self {
            schema,
            grammar,
            extraction: 0,
            resolver: 0,
        }
    }

    fingerprint_builder!(with_extraction, extraction, "Задаёт версию extraction.");
    fingerprint_builder!(with_resolver, resolver, "Задаёт версию resolver.");

    fingerprint_reader!(schema, schema, "Возвращает версию формата записей анализа.");
    fingerprint_reader!(grammar, grammar, "Возвращает версию грамматики.");
    fingerprint_reader!(extraction, extraction, "Возвращает версию extraction.");
    fingerprint_reader!(resolver, resolver, "Возвращает версию resolver.");
}

/// Полный ключ derived-значения, исключающий выдачу несовместимого поколения.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CacheKey {
    root: RootId,
    analysis: AnalysisFingerprints,
    project_configuration: ContentHash,
    content: ContentHash,
}

impl CacheKey {
    /// Создаёт ключ из identity корня, версий анализа и content fingerprint.
    pub const fn new(root: RootId, analysis: AnalysisFingerprints, content: ContentHash) -> Self {
        Self {
            root,
            analysis,
            project_configuration: ContentHash::from_bytes([0; 32]),
            content,
        }
    }

    /// Задаёт хэш конфигурации проекта.
    #[must_use]
    pub const fn with_project_configuration(mut self, project_configuration: ContentHash) -> Self {
        self.project_configuration = project_configuration;
        self
    }

    /// Возвращает корень, к которому относится derived-значение.
    pub const fn root(&self) -> RootId {
        self.root
    }

    /// Возвращает версии алгоритмов анализа.
    pub const fn analysis(&self) -> AnalysisFingerprints {
        self.analysis
    }

    /// Возвращает хэш конфигурации проекта.
    pub const fn project_configuration(&self) -> ContentHash {
        self.project_configuration
    }

    /// Возвращает content fingerprint.
    pub const fn content(&self) -> ContentHash {
        self.content
    }

    pub(crate) fn encode(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}
