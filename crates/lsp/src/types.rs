use std::{collections::HashSet, path::PathBuf};

use codeview_model::{DocumentRevision, QueryId, RootRevision, SourceLocation};
use serde::{Deserialize, Serialize};

use crate::LspError;

/// Язык, для которого запускается отдельный сервер внутри корня.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Language {
    /// C#.
    CSharp,
    /// Rust.
    Rust,
    /// Go.
    Go,
    /// Python.
    Python,
    /// TypeScript.
    TypeScript,
    /// JavaScript.
    JavaScript,
}

impl Language {
    /// Расширения, которые обслуживает один typescript-language-server.
    pub fn ecma(path: &str) -> Option<Self> {
        match path.rsplit_once('.')?.1 {
            "ts" | "tsx" | "mts" | "cts" => Some(Self::TypeScript),
            "js" | "jsx" | "mjs" | "cjs" => Some(Self::JavaScript),
            _ => None,
        }
    }

    pub(crate) fn document_id(self, path: &str) -> &'static str {
        if !matches!(self, Self::JavaScript | Self::TypeScript) {
            return self.lsp_id();
        }
        match path.rsplit_once('.') {
            Some((_, "tsx")) => "typescriptreact",
            Some((_, "jsx")) => "javascriptreact",
            _ => Self::ecma(path).unwrap_or(self).lsp_id(),
        }
    }

    /// Возвращает идентификатор языка для `textDocument/didOpen`.
    pub const fn lsp_id(self) -> &'static str {
        match self {
            Self::CSharp => "csharp",
            Self::Rust => "rust",
            Self::Go => "go",
            Self::Python => "python",
            Self::TypeScript => "typescript",
            Self::JavaScript => "javascript",
        }
    }
}

/// Наблюдаемое состояние сервера конкретного языка и корня.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ServerState {
    /// Исполняемый файл не найден.
    NotInstalled,
    /// Сервер найден и может быть запущен лениво.
    Ready {
        /// Найденный исполняемый файл.
        executable: PathBuf,
    },
    /// Выполняется запуск и handshake.
    Starting,
    /// Handshake завершён, сервер принимает запросы.
    Running,
    /// Последний запуск или shutdown завершился ошибкой.
    Failed {
        /// Диагностика для панели Language servers.
        reason: String,
    },
}

/// Согласованная кодировка `Position.character`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PositionEncoding {
    /// Байты UTF-8.
    Utf8,
    /// Code units UTF-16, значение по умолчанию LSP.
    Utf16,
    /// Unicode scalar values.
    Utf32,
}

/// Режим синхронизации, выбранный сервером.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextSync {
    /// Каждое изменение передаёт весь документ.
    Full,
    /// Сервер принимает изменения диапазонов; клиент также может передать весь текст.
    Incremental,
}

/// Возможности, которые влияют на symbol queries MVP-0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Capability {
    /// `textDocument/definition`.
    Definition,
    /// `textDocument/references`.
    References,
    /// `textDocument/implementation`.
    Implementation,
    /// `textDocument/typeDefinition`.
    TypeDefinition,
    /// Prepare, incoming и outgoing call hierarchy.
    CallHierarchy,
    /// Prepare, supertypes и subtypes type hierarchy.
    TypeHierarchy,
}

/// Подтверждённые сервером возможности сессии.
#[derive(Debug, Clone)]
pub struct NegotiatedCapabilities {
    pub(crate) encoding: PositionEncoding,
    pub(crate) sync: TextSync,
    pub(crate) supported: HashSet<Capability>,
}

impl NegotiatedCapabilities {
    /// Возвращает согласованную кодировку позиций.
    pub const fn position_encoding(&self) -> PositionEncoding {
        self.encoding
    }

    /// Возвращает согласованный режим синхронизации.
    pub const fn text_sync(&self) -> TextSync {
        self.sync
    }

    /// Проверяет наличие конкретной возможности у сервера.
    pub fn supports(&self, capability: Capability) -> bool {
        self.supported.contains(&capability)
    }
}

/// Вид запроса выбранного символа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum QueryKind {
    /// Определения.
    Definition,
    /// Использования, включая объявление.
    References,
    /// Реализации.
    Implementation,
    /// Определения типов.
    TypeDefinition,
    /// Входящие вызовы.
    Callers,
    /// Исходящие вызовы.
    Callees,
    /// Базовые типы.
    Ancestors,
    /// Производные типы.
    Descendants,
}

impl QueryKind {
    pub(crate) const fn capability(self) -> Capability {
        match self {
            Self::Definition => Capability::Definition,
            Self::References => Capability::References,
            Self::Implementation => Capability::Implementation,
            Self::TypeDefinition => Capability::TypeDefinition,
            Self::Callers | Self::Callees => Capability::CallHierarchy,
            Self::Ancestors | Self::Descendants => Capability::TypeHierarchy,
        }
    }
}

/// Типизированный статус ответа language server.
#[derive(Debug)]
#[non_exhaustive]
pub enum QueryStatus {
    /// Сервер поддержал запрос и вернул locations, возможно пустой список.
    Success(Vec<SourceLocation>),
    /// Сервер не объявил необходимую capability.
    Unsupported(Capability),
    /// Транспорт, процесс, протокол или преобразование завершились ошибкой.
    Failed(LspError),
    /// Запрос отменён клиентом или сервер подтвердил отмену.
    Cancelled,
    /// Во время запроса изменилась ревизия корня или документа.
    Stale,
}

/// Ревизии входов, к которым относится ответ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryContext {
    pub(crate) query_id: QueryId,
    pub(crate) root_revision: RootRevision,
    pub(crate) document_revision: Option<DocumentRevision>,
}

impl QueryContext {
    /// Возвращает идентификатор исходного запроса.
    pub const fn query_id(self) -> QueryId {
        self.query_id
    }

    /// Возвращает ревизию корня на момент запуска.
    pub const fn root_revision(self) -> RootRevision {
        self.root_revision
    }

    /// Возвращает хэш содержимого, если snapshot документа был получен.
    pub const fn document_revision(self) -> Option<DocumentRevision> {
        self.document_revision
    }
}

/// Ответ, сохраняющий query и revision lineage для любого статуса.
#[derive(Debug)]
pub struct QueryOutcome {
    pub(crate) context: QueryContext,
    pub(crate) status: QueryStatus,
    pub(crate) call_sites: Vec<Vec<SourceLocation>>,
}

impl QueryOutcome {
    /// Возвращает идентификатор и ревизии входов.
    pub const fn context(&self) -> QueryContext {
        self.context
    }

    /// Возвращает типизированный результат запроса.
    pub const fn status(&self) -> &QueryStatus {
        &self.status
    }

    /// Возвращает места вызовов в порядке целей `QueryStatus::Success`.
    /// Для остальных запросов и неуспешных ответов список пуст.
    pub fn call_sites(&self) -> &[Vec<SourceLocation>] {
        &self.call_sites
    }

    /// Исключает внешние файлы внутри временной области.
    /// Для иерархии вызовов сохраняет связь целей с группами мест вызова.
    pub fn omit_external_files_in(&mut self, directory: &std::path::Path) {
        let QueryStatus::Success(locations) = &mut self.status else {
            return;
        };
        let keep = |location: &SourceLocation| {
            location
                .workspace()
                .err()
                .and_then(|external| external.url().to_file_path().ok())
                .is_none_or(|file| !file.starts_with(directory))
        };
        if self.call_sites.is_empty() {
            locations.retain(keep);
            return;
        }
        let destinations = std::mem::take(locations);
        let call_sites = std::mem::take(&mut self.call_sites);
        for (destination, mut sites) in destinations.into_iter().zip(call_sites) {
            if keep(&destination) {
                sites.retain(keep);
                locations.push(destination);
                self.call_sites.push(sites);
            }
        }
    }
}

#[cfg(test)]
mod tests;
