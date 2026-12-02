use codeview_analysis::AnalysisError;
use codeview_graph::GraphError;
use codeview_layout::LayoutError;
use codeview_model::OperationId;
use codeview_persistence::{PersistenceError, RootPathError};
use codeview_source::SourceError;
use thiserror::Error;

/// Ошибка открытия, выполнения или завершения координатора workspace.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum WorkspaceError {
    /// Ошибка readonly filesystem pipeline.
    #[error(transparent)]
    Source(#[from] SourceError),
    /// Ошибка инициализации или выполнения анализатора.
    #[error(transparent)]
    Analysis(#[from] AnalysisError),
    /// Атомарный graph commit отклонён.
    #[error(transparent)]
    Graph(#[from] GraphError),
    /// Не удалось обновить геометрию.
    #[error(transparent)]
    Layout(#[from] LayoutError),
    /// Ошибка durable store или derived cache.
    #[error(transparent)]
    Persistence(#[from] PersistenceError),
    /// Канонизированный корень не удалось представить как durable absolute path.
    #[error(transparent)]
    RootPath(#[from] RootPathError),
    /// Операция отменена вызывающей стороной или более новой операцией.
    #[error("workspace operation {0:?} was cancelled")]
    Cancelled(OperationId),
    /// Монотонная ревизия корня исчерпана.
    #[error("workspace root revision is exhausted")]
    RootRevisionExhausted,
    /// Единственный writer уже завершил работу.
    #[error("workspace coordinator is closed")]
    Closed,
    /// Очередь команд временно заполнена.
    #[error("workspace command queue is full")]
    Busy,
    /// Фоновый blocking worker завершился без результата.
    #[error("workspace blocking worker failed: {0}")]
    Worker(#[from] tokio::task::JoinError),
}
