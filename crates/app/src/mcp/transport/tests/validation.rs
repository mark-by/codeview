use anyhow::{Result, bail};
use serde_json::json;

use super::{
    Client, Event, INITIALIZE, PING, Request, Response, SESSION, Session, next, respond, start,
};

#[tokio::test]
async fn invalid_headers_reject_initialize_before_creating_a_session() -> Result<()> {
    let (server, events) = start()?;
    for (name, value, status) in [
        ("Authorization", None, 401),
        ("Authorization", Some("Bearer wrong"), 401),
        ("Host", Some("example.org"), 403),
        ("Origin", Some("https://example.org"), 403),
        ("Content-Type", Some("text/plain"), 415),
        ("Accept", Some("application/json"), 406),
        ("Accept", Some("text/event-stream"), 406),
        ("Accept", None, 406),
    ] {
        // Меняем только один заголовок корректного запроса.
        let mut request = Request::post(&server, INITIALIZE)?;
        if let Some(value) = value {
            request.headers.insert(name, value.into());
        } else {
            request.headers.remove(name);
        }

        let response = request.expect_status(status).await?;

        if status == 401 {
            assert_eq!(response.header("WWW-Authenticate"), Some("Bearer"));
        }
        assert!(response.header(SESSION).is_none());
        assert!(events.is_empty() && !events.is_closed());
    }
    Ok(())
}

#[tokio::test]
async fn unknown_route_does_not_open_a_session() -> Result<()> {
    let (server, events) = start()?;
    let mut request = Request::post(&server, INITIALIZE)?;
    request.path = "/other";

    request.expect_status(404).await?;

    assert!(events.is_empty() && !events.is_closed());
    Ok(())
}

#[tokio::test]
async fn only_initialize_with_an_id_can_start_a_session() -> Result<()> {
    let (server, events) = start()?;
    for body in [
        "",
        "{",
        "[]",
        PING,
        r#"{"jsonrpc":"2.0","method":"initialize"}"#,
    ] {
        let response = Request::post(&server, body)?.expect_status(400).await?;

        assert!(response.header(SESSION).is_none());
        assert!(events.is_empty() && !events.is_closed());
    }
    Ok(())
}

#[tokio::test]
async fn failed_initialize_releases_the_pending_session() -> Result<()> {
    let (server, mut events) = start()?;
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;

    let stream = Request::post(&server, body)?.send().await?;
    let Event::Connected(id) = next(&mut events).await? else {
        bail!("Нет события подключения");
    };
    respond(&mut events, id, &mut Session::default()).await?;
    let response = Response::read(stream, 200).await?;

    assert_eq!(
        response.json()?.pointer("/error/code"),
        Some(&json!(-32602))
    );
    assert!(response.header(SESSION).is_none());
    assert!(matches!(next(&mut events).await?, Event::Disconnected(n) if n == id));
    Ok(())
}

#[tokio::test]
async fn version_mismatch_rejects_request_before_dispatch() -> Result<()> {
    let (server, mut events) = start()?;
    let client = Client::connect(&server, &mut events).await?;
    let mut request = client.request(&server, PING)?;
    request
        .headers
        .insert("MCP-Protocol-Version", "2025-06-18".into());

    request.expect_status(400).await?;

    assert!(events.is_empty() && !events.is_closed());
    Ok(())
}
