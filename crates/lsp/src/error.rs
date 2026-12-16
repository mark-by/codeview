use codeview_model::FileId;
use thiserror::Error;

use crate::Language;

/// Ошибка запуска, синхронизации или преобразования LSP-данных.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum LspError {
    /// Корень не был зарегистрирован.
    #[error("workspace root is not registered")]
    UnknownRoot,
    /// Повторная регистрация того же идентификатора запрещена.
    #[error("workspace root is already registered")]
    RootAlreadyRegistered,
    /// Корень должен быть абсолютным путём к существующему каталогу.
    #[error("workspace root must be an existing absolute directory")]
    InvalidRoot,
    /// Не найден исполняемый файл сервера.
    #[error("language server is not installed for {0:?}")]
    NotInstalled(Language),
    /// Сервер C# требует исполняемый файл dotnet.
    #[error(
        "csharp-ls could not start: dotnet was not found. Locate dotnet or install the .NET SDK."
    )]
    MissingDotnet,
    /// rust-analyzer не подтвердил готовность workspace до истечения срока запуска.
    #[error("timed out waiting for rust-analyzer workspace readiness")]
    WorkspaceReadyTimeout,
    /// Защищённый режим Rust LSP недоступен.
    #[error("read-only Rust LSP sandbox unavailable: {reason}")]
    RustSandboxUnavailable {
        /// Причина отказа в запуске.
        reason: String,
    },
    /// rust-analyzer не смог полностью загрузить проект в защищённом режиме.
    #[error("read-only Rust workspace analysis failed: {message}")]
    RustWorkspaceUnavailable {
        /// Диагностика rust-analyzer.
        message: String,
    },
    /// Пустое имя программы не может быть запущено.
    #[error("language server program must not be empty")]
    EmptyProgram,
    /// Относительный путь зависит от рабочего каталога процесса.
    #[error("Укажите имя команды или абсолютный путь к серверу")]
    RelativeProgram,
    /// Файл принадлежит другому корню сессии.
    #[error("document belongs to another workspace root: {0:?}")]
    WrongRoot(FileId),
    /// Сервер не согласовал синхронизацию open/change.
    #[error("language server does not support document synchronization")]
    DocumentSyncUnsupported,
    /// Документ уже открыт в этой сессии.
    #[error("document is already open: {0:?}")]
    DocumentAlreadyOpen(FileId),
    /// Изменение или запрос относится к неоткрытому документу.
    #[error("document is not open: {0:?}")]
    DocumentNotOpen(FileId),
    /// Диапазон версий LSP исчерпан.
    #[error("document version overflow: {0:?}")]
    VersionExhausted(FileId),
    /// Ревизия live workspace не может двигаться назад.
    #[error("workspace revision moved backwards")]
    RevisionRegression,
    /// Сервер выбрал неподдерживаемую кодировку.
    #[error("unsupported position encoding: {0}")]
    UnsupportedPositionEncoding(String),
    /// URI ответа не удалось разобрать или прочитать.
    #[error("invalid or unreadable location URI {uri}: {reason}")]
    InvalidLocationUri {
        /// Исходный URI ответа.
        uri: String,
        /// Причина отклонения URI.
        reason: String,
    },
    /// Путь внутри корня не представим доменной моделью.
    #[error("invalid workspace path: {0}")]
    InvalidWorkspacePath(String),
    /// Ошибка преобразования позиции.
    #[error(transparent)]
    Position(#[from] PositionError),
    /// Ошибка JSON-RPC или stdio.
    #[error(transparent)]
    Transport(#[from] TransportError),
    /// Ошибка конкретного JSON-RPC request.
    #[error(transparent)]
    Request(#[from] RequestError),
    /// Ошибка кодирования параметров или декодирования ответа.
    #[error("JSON serialization failed: {0}")]
    Json(#[from] serde_json::Error),
    /// Ошибка чтения корня или location с диска.
    #[error("filesystem operation failed: {0}")]
    Io(#[from] std::io::Error),
}

/// Нарушение инварианта позиции или диапазона текста.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum PositionError {
    /// Byte offset находится вне текста или не на границе UTF-8.
    #[error("byte offset is outside text or inside a UTF-8 sequence")]
    InvalidByteOffset,
    /// LSP position указывает на несуществующую строку или внутрь code unit.
    #[error("LSP position does not identify a text boundary")]
    InvalidPosition,
    /// Смещение не представимо `u32` доменной модели.
    #[error("text offset exceeds the supported u32 range")]
    OffsetOverflow,
}

/// Ошибка Content-Length framing или stdio process.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum TransportError {
    /// В заголовках кадра отсутствует Content-Length.
    #[error("LSP frame is missing Content-Length")]
    MissingContentLength,
    /// Content-Length не является корректным размером.
    #[error("invalid Content-Length header")]
    InvalidContentLength,
    /// Кадр превышает ограничение 16 MiB.
    #[error("LSP frame exceeds 16 MiB")]
    FrameTooLarge,
    /// Обязательный stdin/stdout/stderr не был получен от процесса.
    #[error("language server stdio pipe is unavailable")]
    PipeUnavailable,
    /// Ошибка операционной системы или pipe.
    #[error("language server I/O failed: {0}")]
    Io(#[from] std::io::Error),
    /// Тело кадра не является JSON.
    #[error("invalid JSON-RPC frame: {0}")]
    Json(#[from] serde_json::Error),
}

/// Ошибка ожидания или выполнения JSON-RPC request.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum RequestError {
    /// `CancellationToken` отменён до ответа.
    #[error("request was cancelled")]
    Cancelled,
    /// Ответ не получен за установленный timeout.
    #[error("request timed out")]
    Timeout,
    /// Процесс завершился или response channel закрыт.
    #[error("language server connection is closed")]
    Closed,
    /// Ответ не содержит обязательных полей JSON-RPC.
    #[error("invalid JSON-RPC response: {0}")]
    InvalidResponse(&'static str),
    /// Сервер вернул JSON-RPC error object.
    #[error("language server error {code}: {message}")]
    Remote {
        /// Числовой код JSON-RPC или LSP.
        code: i64,
        /// Сообщение сервера без завершения процесса.
        message: String,
    },
    /// Ошибка записи запроса.
    #[error(transparent)]
    Transport(#[from] TransportError),
    /// Ответ не соответствует типу метода.
    #[error("invalid JSON-RPC payload: {0}")]
    Json(#[from] serde_json::Error),
}
