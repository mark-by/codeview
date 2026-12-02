use lsp_types::error_codes;

use crate::{LspError, QueryStatus, RequestError};

#[derive(Debug)]
pub(crate) enum Failure {
    Request(RequestError),
    Other(LspError),
}

impl From<RequestError> for Failure {
    fn from(error: RequestError) -> Self {
        Self::Request(error)
    }
}

impl From<LspError> for Failure {
    fn from(error: LspError) -> Self {
        Self::Other(error)
    }
}

pub(crate) fn failure_status(failure: Failure) -> QueryStatus {
    match failure {
        Failure::Request(RequestError::Cancelled) => QueryStatus::Cancelled,
        Failure::Request(RequestError::Remote { code, message }) => remote_failure(code, message),
        Failure::Request(RequestError::Timeout) => {
            QueryStatus::Failed(LspError::Request(RequestError::Timeout))
        }
        Failure::Request(RequestError::Closed) => {
            QueryStatus::Failed(LspError::Request(RequestError::Closed))
        }
        Failure::Request(RequestError::InvalidResponse(field)) => {
            QueryStatus::Failed(LspError::Request(RequestError::InvalidResponse(field)))
        }
        Failure::Request(RequestError::Transport(error)) => {
            QueryStatus::Failed(LspError::Request(RequestError::Transport(error)))
        }
        Failure::Request(RequestError::Json(error)) => {
            QueryStatus::Failed(LspError::Request(RequestError::Json(error)))
        }
        Failure::Other(error) => QueryStatus::Failed(error),
    }
}

fn remote_failure(code: i64, message: String) -> QueryStatus {
    if code == error_codes::REQUEST_CANCELLED {
        return QueryStatus::Cancelled;
    }
    if code == error_codes::CONTENT_MODIFIED {
        return QueryStatus::Stale;
    }
    QueryStatus::Failed(LspError::Request(RequestError::Remote { code, message }))
}

#[cfg(test)]
mod tests;
