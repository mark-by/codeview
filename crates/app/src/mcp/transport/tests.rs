use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::json;
use tokio::{io::AsyncReadExt, net::TcpStream, sync::mpsc, time::timeout};

use super::super::protocol::Session;
use super::{Event, Server};
use http::{Request, Response};

mod http;
mod validation;

const TIMEOUT: Duration = Duration::from_secs(5);
const VERSION: &str = "2025-11-25";
const SESSION: &str = "Mcp-Session-Id";
const INITIALIZE: &str = r#"{
    "jsonrpc":"2.0","id":1,"method":"initialize",
    "params":{"protocolVersion":"2025-11-25","capabilities":{},
              "clientInfo":{"name":"tester","version":"1"}}
}"#;
const PING: &str = r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#;

fn start() -> Result<(Server, mpsc::Receiver<Event>)> {
    let (events, receiver) = mpsc::channel(1);
    Ok((Server::start(events, 0)?, receiver))
}

#[tokio::test]
async fn occupied_port_does_not_fall_back_to_another_port() -> Result<()> {
    let (server, _receiver) = start()?;
    let (events, _other_receiver) = mpsc::channel(1);

    let Err(error) = Server::start(events, server.port()) else {
        bail!("Сервер запустился при занятом порте");
    };

    assert_eq!(
        error.downcast::<std::io::Error>()?.kind(),
        std::io::ErrorKind::AddrInUse
    );
    Ok(())
}

async fn next(events: &mut mpsc::Receiver<Event>) -> Result<Event> {
    timeout(TIMEOUT, events.recv())
        .await?
        .context("Нет события")
}

struct Client {
    id: u64,
    key: String,
    session: Session,
}

impl Client {
    async fn connect(server: &Server, events: &mut mpsc::Receiver<Event>) -> Result<Self> {
        let stream = Request::post(server, INITIALIZE)?.send().await?;
        let Event::Connected(id) = next(events).await? else {
            bail!("Нет события подключения");
        };
        let mut session = Session::default();
        respond(events, id, &mut session).await?;
        let response = Response::read(stream, 200).await?;
        assert_eq!(
            response.json()?.pointer("/result/protocolVersion"),
            Some(&json!(VERSION))
        );
        let key = response
            .header(SESSION)
            .context("Нет идентификатора сессии")?;
        assert!(uuid::Uuid::parse_str(key).is_ok());
        Ok(Self {
            id,
            key: key.to_owned(),
            session,
        })
    }

    fn request<'a>(&self, server: &Server, body: &'a str) -> Result<Request<'a>> {
        let mut request = Request::post(server, body)?;
        request.headers.insert(SESSION, self.key.clone());
        Ok(request)
    }

    async fn call(
        &mut self,
        events: &mut mpsc::Receiver<Event>,
        request: &Request<'_>,
    ) -> Result<serde_json::Value> {
        let stream = request.send().await?;
        respond(events, self.id, &mut self.session).await?;
        Response::read(stream, 200).await?.json()
    }
}

async fn respond(
    events: &mut mpsc::Receiver<Event>,
    expected: u64,
    session: &mut Session,
) -> Result<()> {
    let Event::Line { id, bytes, reply } = next(events).await? else {
        bail!("Нет запроса MCP");
    };
    assert_eq!(id, expected);
    let response = session.handle(&bytes, |_, _| Err("Вызов инструмента не ожидался".into()));
    assert!(reply.send(response).is_ok());
    Ok(())
}

#[tokio::test]
async fn seventeenth_session_is_rejected_without_evicting_the_first() -> Result<()> {
    let (server, mut events) = start()?;
    let mut first = Client::connect(&server, &mut events).await?;
    for _ in 1..16 {
        Client::connect(&server, &mut events).await?;
    }

    Request::post(&server, INITIALIZE)?
        .expect_status(429)
        .await?;

    let ping = first.request(&server, PING)?;
    let response = first.call(&mut events, &ping).await?;
    assert_eq!(response, json!({"jsonrpc":"2.0","id":2,"result":{}}));
    Ok(())
}

#[tokio::test]
async fn body_limit_accepts_one_mib_and_rejects_one_more_byte() -> Result<()> {
    let (server, mut events) = start()?;
    let mut client = Client::connect(&server, &mut events).await?;
    // Последняя скобка должна дойти до Session без обрезки.
    let mut body = " ".repeat(1_048_576 - PING.len());
    body.push_str(PING);
    let request = client.request(&server, &body)?;
    let response = client.call(&mut events, &request).await?;
    assert_eq!(response.get("result"), Some(&json!({})));

    body.push(' ');
    client.request(&server, &body)?.expect_status(413).await?;
    assert!(events.is_empty());
    Ok(())
}

#[tokio::test]
async fn notification_and_tools_list_share_one_session_across_connections() -> Result<()> {
    let (server, mut events) = start()?;
    let mut client = Client::connect(&server, &mut events).await?;
    let initialized = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
    let mut notify = client.request(&server, initialized)?;
    notify
        .headers
        .insert("Origin", format!("http://{}", notify.address));

    let stream = notify.send().await?;
    respond(&mut events, client.id, &mut client.session).await?;
    let accepted = Response::read(stream, 202).await?;
    assert_eq!(accepted.body, "");

    // tools/list доступен только после уведомления об инициализации.
    let list = client.request(&server, r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#)?;
    let result = client.call(&mut events, &list).await?;
    assert_eq!(result.get("id"), Some(&json!(3)));
    assert!(
        result
            .pointer("/result/tools")
            .is_some_and(serde_json::Value::is_array)
    );
    Ok(())
}

#[tokio::test]
async fn unknown_session_does_not_dispatch_to_an_existing_client() -> Result<()> {
    let (server, mut events) = start()?;
    let client = Client::connect(&server, &mut events).await?;
    let mut request = client.request(&server, PING)?;
    request
        .headers
        .insert(SESSION, "00000000-0000-0000-0000-000000000000".into());

    request.expect_status(404).await?;

    assert!(events.is_empty());
    Ok(())
}

#[tokio::test]
async fn revocation_interrupts_pending_reply_without_closing_other_clients() -> Result<()> {
    let (server, mut events) = start()?;
    let first = Client::connect(&server, &mut events).await?;
    let mut second = Client::connect(&server, &mut events).await?;
    let request = first.request(&server, PING)?;
    let stream = request.send().await?;
    let Event::Line { id, reply, .. } = next(&mut events).await? else {
        bail!("Нет ожидающего запроса");
    };
    assert_eq!(id, first.id);

    server.disconnect(first.id);

    Response::read(stream, 404).await?;
    assert!(reply.is_closed());
    request.expect_status(404).await?;
    let ping = second.request(&server, PING)?;
    let response = second.call(&mut events, &ping).await?;
    assert_eq!(response.get("result"), Some(&json!({})));
    Ok(())
}

#[tokio::test]
async fn delete_disconnects_the_session_and_invalidates_its_key() -> Result<()> {
    let (server, mut events) = start()?;
    let client = Client::connect(&server, &mut events).await?;
    let mut delete = client.request(&server, "")?;
    delete.method = "DELETE";

    let response = delete.expect_status(204).await?;

    assert_eq!(response.body, "");
    assert!(matches!(next(&mut events).await?, Event::Disconnected(id) if id == client.id));
    client.request(&server, PING)?.expect_status(404).await?;
    delete.expect_status(404).await?;
    assert!(events.is_empty());
    Ok(())
}

#[tokio::test]
async fn get_reports_supported_methods() -> Result<()> {
    let (server, events) = start()?;
    let mut request = Request::post(&server, "")?;
    request.method = "GET";

    let response = request.expect_status(405).await?;

    assert_eq!(response.header("Allow"), Some("POST, DELETE"));
    assert!(events.is_empty());
    Ok(())
}

#[tokio::test]
async fn stopping_server_closes_listener_and_pending_request() -> Result<()> {
    // Вне диапазона динамических портов: соседний тест не займёт адрес между drop и connect.
    let addresses: Vec<_> = (16000..16100)
        .map(|port| std::net::SocketAddr::from(([127, 0, 0, 1], port)))
        .collect();
    let listener = std::net::TcpListener::bind(addresses.as_slice())?;
    let (sender, mut events) = mpsc::channel(1);
    let server = Server::listen(listener, sender)?;
    let client = Client::connect(&server, &mut events).await?;
    let request = client.request(&server, PING)?;
    let mut stream = request.send().await?;
    let Event::Line { reply, .. } = next(&mut events).await? else {
        bail!("Нет ожидающего запроса");
    };

    drop(server);

    // Закрытие канала подтверждает завершение фоновых задач без задержки по таймеру.
    assert!(timeout(TIMEOUT, events.recv()).await?.is_none());
    assert!(reply.is_closed());
    assert_eq!(timeout(TIMEOUT, stream.read(&mut [0])).await??, 0);
    let connection = timeout(TIMEOUT, TcpStream::connect(request.address)).await?;
    assert_eq!(
        connection.err().map(|e| e.kind()),
        Some(std::io::ErrorKind::ConnectionRefused)
    );
    Ok(())
}
