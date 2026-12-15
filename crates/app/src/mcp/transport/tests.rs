use std::{fs, os::unix::fs::PermissionsExt, time::Duration};

use anyhow::{Context, Result, bail};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    sync::mpsc,
    time::timeout,
};

use super::{Event, Server};

const TIMEOUT: Duration = Duration::from_secs(5);

fn start() -> Result<(Server, mpsc::Receiver<Event>)> {
    let (events, receiver) = mpsc::channel(1);
    Ok((Server::start(events)?, receiver))
}

async fn next(events: &mut mpsc::Receiver<Event>) -> Result<Event> {
    timeout(TIMEOUT, events.recv())
        .await?
        .context("Нет события")
}

async fn connect(server: &Server, events: &mut mpsc::Receiver<Event>) -> Result<(UnixStream, u64)> {
    let client = UnixStream::connect(server.socket()).await?;
    let Event::Connected(id) = next(events).await? else {
        bail!("Нет события подключения");
    };
    Ok((client, id))
}

#[tokio::test]
async fn notification_has_no_output_before_next_reply() -> Result<()> {
    // Подключаем клиента и отправляем две строки одним пакетом.
    let (server, mut events) = start()?;
    let (mut client, id) = connect(&server, &mut events).await?;
    client.write_all(b"{}\r\n{\"id\":1}\n").await?;

    // На уведомление ответ не нужен.
    for (expected, response) in [
        (b"{}".as_slice(), None),
        (b"{\"id\":1}", Some(b"42".to_vec())),
    ] {
        let Event::Line {
            id: sender,
            bytes,
            reply,
        } = next(&mut events).await?
        else {
            bail!("Нет запроса");
        };
        assert_eq!(sender, id);
        assert_eq!(bytes, expected);
        assert!(reply.send(response).is_ok());
    }

    // Клиент получает только ответ на второй запрос.
    let mut buffer = [0; 3];
    timeout(TIMEOUT, client.read_exact(&mut buffer)).await??;
    assert_eq!(&buffer, b"42\n");
    Ok(())
}

#[tokio::test]
async fn revocation_interrupts_pending_reply_without_closing_other_clients() -> Result<()> {
    // Первый клиент ждёт ответа, второй подключён независимо.
    let (server, mut events) = start()?;
    let (mut first, id) = connect(&server, &mut events).await?;
    let (mut second, other) = connect(&server, &mut events).await?;
    first.write_all(b"{}\n").await?;
    let Event::Line { reply, .. } = next(&mut events).await? else {
        bail!("Нет запроса");
    };

    server.disconnect(id);

    // Отзыв закрывает сокет даже при незавершённой обработке запроса.
    assert!(matches!(next(&mut events).await?, Event::Disconnected(n) if n == id));
    assert!(reply.is_closed());
    assert_eq!(timeout(TIMEOUT, first.read(&mut [0])).await??, 0);
    second.write_all(b"{}\n").await?;
    assert!(matches!(next(&mut events).await?, Event::Line { id: n, .. } if n == other));
    Ok(())
}

#[tokio::test]
async fn relay_drains_last_response_after_input_eof() -> Result<()> {
    let (client, mut server) = UnixStream::pair()?;
    let mut output = Vec::new();
    let request = b"{}\n".as_slice();
    let response = b"42\n";
    let peer = async {
        let mut received = Vec::new();
        server.read_to_end(&mut received).await?;
        assert_eq!(received, request);
        server.write_all(response).await?;
        server.shutdown().await
    };

    let relay = super::relay(client, request, &mut output);
    timeout(TIMEOUT, async { tokio::try_join!(relay, peer) }).await??;

    assert_eq!(&output, response);
    Ok(())
}

#[tokio::test]
async fn relay_preserves_empty_lines_for_protocol_validation() -> Result<()> {
    let mut output = Vec::new();
    super::forward(b"\n{}\n".as_slice(), &mut output).await?;
    assert_eq!(output, b"\n{}\n");
    Ok(())
}

#[tokio::test]
async fn response_must_fit_one_line() -> Result<()> {
    let mut output = Vec::new();
    for invalid in [b"{}\n{}".to_vec(), vec![b' '; 1_048_577]] {
        assert!(super::write_line(&mut output, invalid).await.is_err());
    }
    assert_eq!(output, b"");
    super::write_line(&mut output, vec![b' '; 1_048_576]).await?;
    assert_eq!(output.len(), 1_048_577);
    Ok(())
}

#[tokio::test]
async fn full_server_refuses_excess_client() -> Result<()> {
    let (server, mut events) = start()?;
    let mut clients = Vec::new();
    for _ in 0..super::MAX_CLIENTS {
        clients.push(connect(&server, &mut events).await?);
    }

    let mut excess = UnixStream::connect(server.socket()).await?;

    assert_eq!(timeout(TIMEOUT, excess.read(&mut [0])).await??, 0);
    // Отказ новому клиенту не вытесняет уже подключённых.
    let (mut client, id) = clients.pop().context("Нет подключённых клиентов")?;
    client.write_all(b"{}\n").await?;
    assert!(matches!(next(&mut events).await?, Event::Line { id: n, .. } if n == id));
    Ok(())
}

#[tokio::test]
async fn maximum_request_excludes_both_crlf_bytes() -> Result<()> {
    let (server, mut events) = start()?;
    let (mut client, _) = connect(&server, &mut events).await?;
    let mut request = vec![b' '; 1_048_576];
    request.extend_from_slice(b"\r\n");

    timeout(TIMEOUT, client.write_all(&request)).await??;

    let Event::Line { bytes, .. } = next(&mut events).await? else {
        bail!("Запрос на границе лимита отклонён");
    };
    assert_eq!(bytes.len(), 1_048_576);
    Ok(())
}

#[test]
fn stdio_reports_stale_socket_after_server_exit() -> Result<()> {
    let root = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?;
    let socket = root.path().join("stale");
    drop(std::os::unix::net::UnixListener::bind(&socket)?);

    let Err(error) = super::stdio(&socket) else {
        bail!("Подключение к сокету без сервера");
    };
    assert_eq!(
        error
            .downcast_ref::<std::io::Error>()
            .map(std::io::Error::kind),
        Some(std::io::ErrorKind::ConnectionRefused)
    );
    Ok(())
}

#[test]
fn stdio_refuses_symlink_to_socket() -> Result<()> {
    let root = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?;
    let socket = root.path().join("socket");
    let _listener = std::os::unix::net::UnixListener::bind(&socket)?;
    let link = root.path().join("link");
    std::os::unix::fs::symlink(socket, &link)?;

    let result = super::stdio(&link);

    assert!(result.is_err());
    Ok(())
}

#[tokio::test]
async fn oversized_unterminated_request_disconnects_at_first_excess_byte() -> Result<()> {
    let (server, mut events) = start()?;
    let (mut client, id) = connect(&server, &mut events).await?;
    let excess = vec![b'x'; 1_048_577];
    timeout(TIMEOUT, client.write_all(&excess)).await??;
    assert!(matches!(next(&mut events).await?, Event::Disconnected(n) if n == id));
    Ok(())
}

#[tokio::test]
async fn drop_closes_clients_and_removes_private_directory() -> Result<()> {
    let (server, mut events) = start()?;
    let (mut client, _) = connect(&server, &mut events).await?;
    let socket = server.socket().to_owned();
    let directory = socket.parent().context("Нет каталога сокета")?;
    assert_eq!(directory.canonicalize()?, directory);
    assert_eq!(directory.metadata()?.permissions().mode() & 0o777, 0o700);

    drop(server);

    assert!(!directory.try_exists()?);
    assert!(UnixStream::connect(socket).await.is_err());
    assert_eq!(timeout(TIMEOUT, client.read(&mut [0])).await??, 0);
    Ok(())
}

#[tokio::test]
async fn cleanup_preserves_replacement_socket() -> Result<()> {
    let (server, _events) = start()?;
    let socket = server.socket().to_owned();
    let original = socket.with_extension("original");
    fs::rename(&socket, &original)?;
    let replacement = tokio::net::UnixListener::bind(&socket)?;

    drop(server);

    let _client = UnixStream::connect(&socket).await?;
    drop(replacement);
    fs::remove_file(original)?;
    fs::remove_file(&socket)?;
    fs::remove_dir(socket.parent().context("Нет каталога сокета")?)?;
    Ok(())
}

#[tokio::test]
async fn cleanup_preserves_replaced_directory() -> Result<()> {
    let (server, _events) = start()?;
    let directory = server.socket().parent().context("Нет каталога")?.to_owned();
    let original = directory.with_extension("original");
    fs::rename(&directory, &original)?;
    fs::create_dir(&directory)?;

    drop(server);

    assert!(directory.is_dir());
    fs::remove_dir(directory)?;
    fs::remove_file(original.join("mcp.sock"))?;
    fs::remove_dir(original)?;
    Ok(())
}

#[tokio::test]
async fn cleanup_removes_empty_directory_when_socket_is_already_gone() -> Result<()> {
    let (server, _events) = start()?;
    let directory = server.socket().parent().context("Нет каталога")?.to_owned();
    fs::remove_file(server.socket())?;

    drop(server);

    assert!(!directory.try_exists()?);
    Ok(())
}

#[tokio::test]
async fn public_directory_invalidates_endpoint() -> Result<()> {
    let (server, _events) = start()?;
    let directory = server.socket().parent().context("Нет каталога")?;
    super::endpoint::validate(server.socket())?;

    fs::set_permissions(directory, fs::Permissions::from_mode(0o750))?;

    assert!(super::endpoint::validate(server.socket()).is_err());
    Ok(())
}

#[tokio::test]
async fn cleanup_preserves_replacement_file() -> Result<()> {
    let (server, _events) = start()?;
    let socket = server.socket().to_owned();
    fs::remove_file(&socket)?;
    fs::write(&socket, b"other")?;

    drop(server);

    assert_eq!(fs::read(&socket)?, b"other");
    fs::remove_file(&socket)?;
    fs::remove_dir(socket.parent().context("Нет каталога сокета")?)?;
    Ok(())
}
