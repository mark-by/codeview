use std::{collections::HashSet, fmt, io};

use codeview_model::RootId;
use serde_json::{Map, Value, json};

use crate::app::notes::projection;

mod fields;
mod tools;
pub(super) use tools::TOOLS;

pub(super) const MAX_BYTES: usize = 1 << 20;
pub(super) const VERSION: &str = "2025-11-25";
const MAX_REQUESTS: usize = 65_536;

type Params = Map<String, Value>;
type Reply = Result<Value, Error>;

#[derive(Debug)]
pub(in crate::app) enum ToolError {
    Internal(String),
    NoteProjection(projection::Error),
    InvalidArguments,
    InvalidRoot,
    UnknownRoot,
    WorkspaceLoading,
    WorkspaceUnavailable,
}

impl ToolError {
    const fn message(&self) -> &str {
        match self {
            Self::Internal(_) => {
                "Не удалось выполнить команду. Проверьте корень и доступность данных."
            }
            Self::NoteProjection(error) => error.message(),
            Self::InvalidArguments => {
                "Проверьте аргументы по inputSchema. Укажите путь относительно корня без .."
            }
            Self::InvalidRoot => {
                "Поле root требует UUID. Вызовите list_roots и передайте значение root, а не name."
            }
            Self::UnknownRoot => {
                "Этот корень не открыт. Вызовите list_roots и выберите UUID открытого корня."
            }
            Self::WorkspaceLoading => "Дождитесь загрузки рабочей области и повторите вызов.",
            Self::WorkspaceUnavailable => "Откройте рабочую область в CodeView и повторите вызов.",
        }
    }
}

impl From<String> for ToolError {
    fn from(error: String) -> Self {
        Self::Internal(error)
    }
}

impl From<&str> for ToolError {
    fn from(error: &str) -> Self {
        Self::Internal(error.to_owned())
    }
}

impl From<projection::Error> for ToolError {
    fn from(error: projection::Error) -> Self {
        Self::NoteProjection(error)
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Internal(error) => formatter.write_str(error),
            error => formatter.write_str(error.message()),
        }
    }
}

pub(super) fn parse_root(value: &Value) -> Result<RootId, ToolError> {
    value
        .as_str()
        .filter(|raw| !raw.contains(':'))
        .and_then(|raw| uuid::Uuid::parse_str(raw).ok())
        .map(RootId::from_uuid)
        .ok_or(ToolError::InvalidRoot)
}

enum Error {
    Parse,
    Request,
    Method,
    Params,
    NotReady,
    Exhausted,
}

impl Error {
    fn response(self, id: &Value) -> Vec<u8> {
        let (code, message) = match self {
            Self::Parse => (-32_700, "Некорректный JSON"),
            Self::Request => (-32_600, "Некорректный запрос"),
            Self::Method => (-32_601, "Неизвестный метод"),
            Self::Params => (-32_602, "Некорректные параметры"),
            Self::NotReady => (-32_002, "Сначала завершите инициализацию"),
            Self::Exhausted => (-32_000, "Достигнут лимит запросов. Подключитесь заново"),
        };
        json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
            .to_string()
            .into_bytes()
    }
}

#[derive(Default)]
enum Phase {
    #[default]
    New,
    Pending(String),
    Ready(String),
}

#[derive(Default)]
pub(in crate::app) struct Session {
    phase: Phase,
    ids: HashSet<Value>,
}

impl Session {
    pub(crate) fn name(&self) -> Option<&str> {
        match &self.phase {
            Phase::Ready(name) => Some(name),
            Phase::New | Phase::Pending(_) => None,
        }
    }

    pub(crate) fn handle(
        &mut self,
        bytes: &[u8],
        call: impl FnOnce(&str, Value) -> Result<Value, ToolError>,
    ) -> Option<Vec<u8>> {
        let mut message = match parse(bytes) {
            Ok(message) => message,
            Err(error) => return Some(error.response(&Value::Null)),
        };
        let method = message.remove("method")?;
        let method = method.as_str()?;
        let params = message.remove("params").unwrap_or_else(|| json!({}));
        let Some(id) = message.remove("id") else {
            self.notify(method, &params);
            return None;
        };
        if !valid_id(&id) {
            return Some(Error::Request.response(&Value::Null));
        }
        if self.ids.len() >= MAX_REQUESTS {
            return Some(Error::Exhausted.response(&id));
        }
        if !self.ids.insert(id.clone()) {
            return Some(Error::Request.response(&id));
        }
        let result = self.dispatch((method, params), call);
        Some(result.map_or_else(
            |error| error.response(&id),
            |value| {
                let reply = json!({"jsonrpc":"2.0","id":id,"result":value});
                encode(&reply).unwrap_or_else(|_| tools::too_large(&id))
            },
        ))
    }

    fn notify(&mut self, method: &str, params: &Value) {
        if method == "notifications/initialized"
            && empty_params(params)
            && let Phase::Pending(name) = &mut self.phase
        {
            self.phase = Phase::Ready(std::mem::take(name));
        }
    }

    fn dispatch(
        &mut self,
        (method, params): (&str, Value),
        call: impl FnOnce(&str, Value) -> Result<Value, ToolError>,
    ) -> Reply {
        let Value::Object(mut fields) = params else {
            return Err(Error::Params);
        };
        if !fields.remove("_meta").as_ref().is_none_or(Value::is_object) {
            return Err(Error::Params);
        }
        match method {
            "ping" => empty_result(&fields, || json!({})),
            "initialize" => self.initialize(&fields),
            "notifications/initialized" => Err(Error::Request),
            "tools/list" | "tools/call" if self.name().is_none() => Err(Error::NotReady),
            "tools/list" => empty_result(&fields, tools::list),
            "tools/call" => tools::invoke(fields, call),
            _ => Err(Error::Method),
        }
    }

    fn initialize(&mut self, fields: &Params) -> Reply {
        if !matches!(self.phase, Phase::New) {
            return Err(Error::Request);
        }
        let client = fields
            .get("clientInfo")
            .and_then(Value::as_object)
            .ok_or(Error::Params)?;
        let name = text(client.get("name"), 128).ok_or(Error::Params)?;
        if name.starts_with(['/', '\\'])
            || text(client.get("version"), 128).is_none()
            || text(fields.get("protocolVersion"), 64).is_none()
            || !fields.get("capabilities").is_some_and(Value::is_object)
        {
            return Err(Error::Params);
        }
        self.phase = Phase::Pending(name.to_owned());
        Ok(json!({
            "protocolVersion":VERSION,
            "serverInfo":{"name":"CodeView","version":env!("CARGO_PKG_VERSION")},
            "capabilities":{"tools":{}}
        }))
    }
}

// Ограничиваем и текст результата, и весь ответ после экранирования JSON.
#[derive(Default)]
struct Buffer(Vec<u8>);

impl io::Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_BYTES.saturating_sub(self.0.len()) {
            return Err(io::Error::other("Превышен размер ответа MCP"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn encode(value: &Value) -> Result<Vec<u8>, serde_json::Error> {
    let mut buffer = Buffer::default();
    serde_json::to_writer(&mut buffer, value)?;
    Ok(buffer.0)
}

fn parse(bytes: &[u8]) -> Result<Params, Error> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::Request);
    }
    let Value::Object(message) = serde_json::from_slice(bytes).map_err(|_| Error::Parse)? else {
        return Err(Error::Request);
    };
    if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        || !message.get("method").is_some_and(Value::is_string)
        || message.contains_key("result")
        || message.contains_key("error")
    {
        return Err(Error::Request);
    }
    Ok(message)
}

fn valid_id(id: &Value) -> bool {
    id.is_u64() || id.is_i64() || id.as_str().is_some_and(|s| s.len() <= 128)
}

fn empty_params(params: &Value) -> bool {
    params
        .as_object()
        .is_some_and(|fields| fields.iter().all(|(k, v)| k == "_meta" && v.is_object()))
}

fn empty_result(fields: &Params, result: impl FnOnce() -> Value) -> Reply {
    fields.is_empty().then(result).ok_or(Error::Params)
}

fn text(value: Option<&Value>, max: usize) -> Option<&str> {
    value.and_then(Value::as_str).filter(|s| {
        s.chars().count() <= max && !s.trim().is_empty() && !s.contains(char::is_control)
    })
}

#[cfg(test)]
mod tests;
