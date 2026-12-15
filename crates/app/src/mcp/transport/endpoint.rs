use http_body_util::{BodyExt as _, Full, Limited};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    body::{Bytes, Incoming},
    header::{self, HeaderValue},
};
use serde_json::Value;
use uuid::Uuid;

use super::{super::protocol, Endpoint};

const SESSION: &str = "mcp-session-id";
const JSON: &str = "application/json";
type Reply = Response<Full<Bytes>>;

impl Endpoint {
    pub(super) async fn handle(&self, request: Request<Incoming>) -> Reply {
        let (parts, body) = request.into_parts();
        // Если закрыть сокет с непрочитанным телом, клиент может получить RST вместо 401/403.
        let bytes = Limited::new(body, protocol::MAX_BYTES)
            .collect()
            .await
            .map_err(|error| {
                if error.is::<http_body_util::LengthLimitError>() {
                    StatusCode::PAYLOAD_TOO_LARGE
                } else {
                    StatusCode::BAD_REQUEST
                }
            });
        let mut reply = self
            .route(parts, bytes.map(http_body_util::Collected::to_bytes))
            .await
            .unwrap_or_else(empty);
        reply
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        reply
    }

    async fn route(
        &self,
        request: hyper::http::request::Parts,
        body: Result<Bytes, StatusCode>,
    ) -> Result<Reply, StatusCode> {
        let headers = &request.headers;
        self.authorize(headers)?;
        let key = session_key(&request)?;
        let bytes = body?;
        match request.method {
            Method::POST => {
                check_media(headers)?;
                self.post(key, bytes).await
            }
            Method::DELETE => self.terminate(key, bytes).await,
            _ => Err(StatusCode::METHOD_NOT_ALLOWED),
        }
    }

    async fn terminate(&self, key: Option<Uuid>, body: Bytes) -> Result<Reply, StatusCode> {
        if !body.is_empty() {
            return Err(StatusCode::BAD_REQUEST);
        }
        self.sessions
            .delete(key.ok_or(StatusCode::BAD_REQUEST)?)
            .await?;
        Ok(empty(StatusCode::NO_CONTENT))
    }

    fn authorize(&self, headers: &HeaderMap) -> Result<(), StatusCode> {
        let origin = single(headers, "origin").map_err(|_| StatusCode::FORBIDDEN)?;
        if origin.is_some_and(|value| value.strip_prefix("http://") != Some(self.host.as_str()))
            || single(headers, "host")? != Some(self.host.as_str())
        {
            return Err(StatusCode::FORBIDDEN);
        }
        if single(headers, "authorization")? != Some(self.authorization.as_str()) {
            return Err(StatusCode::UNAUTHORIZED);
        }
        Ok(())
    }

    async fn post(&self, key: Option<Uuid>, bytes: Bytes) -> Result<Reply, StatusCode> {
        if let Some(key) = key {
            return Ok(reply(self.sessions.send(key, bytes.to_vec()).await?));
        }
        self.initialize(bytes).await
    }

    async fn initialize(&self, bytes: Bytes) -> Result<Reply, StatusCode> {
        check_initialize(&bytes)?;
        let mut pending = self.sessions.open().await?;
        let response = self.sessions.send(pending.key, bytes.to_vec()).await?;
        let result = response.as_deref().ok_or(StatusCode::BAD_REQUEST)?;
        let body: Value =
            serde_json::from_slice(result).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let mut response = reply(response);
        if body.pointer("/result/protocolVersion").is_some() {
            let id = HeaderValue::from_str(&pending.key.to_string())
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            response.headers_mut().insert(SESSION, id);
            pending.initialized = true;
        }
        Ok(response)
    }
}

fn session_key(request: &hyper::http::request::Parts) -> Result<Option<Uuid>, StatusCode> {
    if request.uri != "/mcp" {
        return Err(StatusCode::NOT_FOUND);
    }
    let version = single(&request.headers, "mcp-protocol-version")?;
    if version.is_some_and(|value| value != protocol::VERSION) {
        return Err(StatusCode::BAD_REQUEST);
    }
    single(&request.headers, SESSION)?
        .map(|value| Uuid::parse_str(value).map_err(|_| StatusCode::NOT_FOUND))
        .transpose()
}

fn check_initialize(bytes: &[u8]) -> Result<(), StatusCode> {
    let init: Value = serde_json::from_slice(bytes).map_err(|_| StatusCode::BAD_REQUEST)?;
    if init.get("method").and_then(Value::as_str) != Some("initialize") || init.get("id").is_none()
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(())
}

fn single<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, StatusCode> {
    let mut values = headers.get_all(name).iter();
    let first = values.next();
    if values.next().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    first
        .map(HeaderValue::to_str)
        .transpose()
        .map_err(|_| StatusCode::BAD_REQUEST)
}

fn check_media(headers: &HeaderMap) -> Result<(), StatusCode> {
    let content = single(headers, "content-type")?.unwrap_or_default();
    if !media(content, JSON) {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let accepts = |kind| {
        headers
            .get_all(header::ACCEPT)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .any(|value| media(value, kind))
    };
    if !accepts(JSON) || !accepts("text/event-stream") {
        return Err(StatusCode::NOT_ACCEPTABLE);
    }
    Ok(())
}

fn media(value: &str, kind: &str) -> bool {
    value
        .split(';')
        .next()
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case(kind))
}

fn reply(bytes: Option<Vec<u8>>) -> Reply {
    let Some(bytes) = bytes else {
        return empty(StatusCode::ACCEPTED);
    };
    let mut response = Response::new(Full::new(Bytes::from(bytes)));
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(JSON));
    response
}

fn empty(status: StatusCode) -> Reply {
    let mut response = Response::new(Full::default());
    *response.status_mut() = status;
    match status {
        StatusCode::UNAUTHORIZED => {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        StatusCode::METHOD_NOT_ALLOWED => {
            response
                .headers_mut()
                .insert(header::ALLOW, HeaderValue::from_static("POST, DELETE"));
        }
        _ => {}
    }
    response
}
