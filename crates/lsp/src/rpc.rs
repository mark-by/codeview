use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::RequestError;

pub(super) struct RpcRequest<'a, P> {
    method: &'a str,
    params: P,
    cancellation: &'a CancellationToken,
}

impl<'a, P> RpcRequest<'a, P> {
    pub(crate) const fn new(
        method: &'a str,
        params: P,
        cancellation: &'a CancellationToken,
    ) -> Self {
        Self {
            method,
            params,
            cancellation,
        }
    }

    pub(crate) fn into_parts(self) -> (&'a str, P, &'a CancellationToken) {
        (self.method, self.params, self.cancellation)
    }
}

pub(super) fn outgoing(id: Option<u64>, method: &str, params: Value) -> Value {
    match (id, params) {
        (Some(id), Value::Null) => json!({"jsonrpc": "2.0", "id": id, "method": method}),
        (Some(id), params) => {
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        }
        (None, Value::Null) => json!({"jsonrpc": "2.0", "method": method}),
        (None, params) => json!({"jsonrpc": "2.0", "method": method, "params": params}),
    }
}

pub(super) fn decode_response<R: DeserializeOwned>(
    method: &str,
    value: &Value,
) -> Result<R, RequestError> {
    if let Some(error) = value.get("error") {
        let code = error
            .get("code")
            .and_then(Value::as_i64)
            .ok_or(RequestError::InvalidResponse("error.code"))?;
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .ok_or(RequestError::InvalidResponse("error.message"))?;
        return Err(RequestError::Remote {
            code,
            message: if code == -32603 {
                internal_error(method, message, error)
            } else {
                message.to_owned()
            },
        });
    }
    let result = value
        .get("result")
        .cloned()
        .ok_or(RequestError::InvalidResponse("result"))?;
    Ok(serde_json::from_value(result)?)
}

fn internal_error(method: &str, message: &str, error: &Value) -> String {
    let detail = error
        .get("data")
        .and_then(|data| data.as_str().or_else(|| data.get("message")?.as_str()))
        .and_then(|text| text.lines().next())
        .map(str::trim)
        .filter(|text| !text.is_empty() && *text != message);
    detail.map_or_else(
        || format!("{method}: {message}"),
        |reason| format!("{method}: {message}: {reason:.320}"),
    )
}

#[cfg(test)]
mod tests;
