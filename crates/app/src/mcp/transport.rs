use std::{collections::BTreeSet, io, path::Path};

use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    sync::{mpsc, oneshot, watch},
    task::{JoinHandle, JoinSet},
};

mod endpoint;
#[cfg(test)]
mod tests;

use endpoint::Endpoint;

const MAX_CLIENTS: usize = 16;
const MAX_LINE: usize = 1024 * 1024;

pub(crate) fn stdio(socket: &Path) -> anyhow::Result<()> {
    endpoint::validate(socket)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        let stream = UnixStream::connect(socket).await?;
        relay(
            stream,
            BufReader::new(tokio::io::stdin()),
            tokio::io::stdout(),
        )
        .await
    });
    // Чтение stdin выполняет блокирующий поток. Разрыв сокета не прерывает это чтение.
    runtime.shutdown_background();
    Ok(result?)
}

async fn relay(
    mut stream: UnixStream,
    input: impl AsyncBufRead + Unpin,
    output: impl AsyncWrite + Unpin,
) -> io::Result<()> {
    let (reader, mut writer) = stream.split();
    let responses = forward(BufReader::new(reader), output);
    tokio::pin!(responses);
    tokio::select! {
        result = &mut responses => result,
        result = forward(input, &mut writer) => {
            result?;
            writer.shutdown().await?;
            // После EOF даём серверу дописать последний ответ, но не ждём зависший сервер.
            tokio::time::timeout(std::time::Duration::from_secs(1), responses)
                .await
                .unwrap_or(Ok(()))
        }
    }
}

async fn forward(
    mut input: impl AsyncBufRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
) -> io::Result<()> {
    while let Some(bytes) = read_line(&mut input).await? {
        write_line(&mut output, bytes).await?;
    }
    Ok(())
}

#[derive(Debug)]
pub(crate) enum Event {
    Connected(u64),
    Line {
        id: u64,
        bytes: Vec<u8>,
        reply: oneshot::Sender<Option<Vec<u8>>>,
    },
    Disconnected(u64),
}

#[derive(Debug)]
pub(crate) struct Server {
    endpoint: Endpoint,
    active: watch::Sender<BTreeSet<u64>>,
    listener: JoinHandle<()>,
}

impl Server {
    pub(crate) fn start(events: mpsc::Sender<Event>) -> anyhow::Result<Self> {
        let (endpoint, socket) = Endpoint::bind()?;
        let active = watch::Sender::new(BTreeSet::new());
        let listener = tokio::spawn(accept(socket, events, active.clone()));
        Ok(Self {
            endpoint,
            active,
            listener,
        })
    }

    pub(crate) fn socket(&self) -> &Path {
        self.endpoint.socket()
    }

    pub(crate) fn disconnect(&self, id: u64) {
        self.active.send_if_modified(|ids| ids.remove(&id));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.listener.abort();
        self.active.send_modify(BTreeSet::clear);
    }
}

async fn accept(
    socket: UnixListener,
    events: mpsc::Sender<Event>,
    active: watch::Sender<BTreeSet<u64>>,
) {
    let mut clients = JoinSet::new();
    let mut ids = 1..=u64::MAX;
    loop {
        let incoming = tokio::select! {
            biased;
            () = events.closed() => break,
            Some(result) = clients.join_next(), if !clients.is_empty() => {
                if let Err(error) = result {
                    tracing::warn!(%error, "Ошибка задачи клиента MCP");
                }
                continue;
            }
            incoming = socket.accept() => incoming,
        };
        let (stream, _) = match incoming {
            Ok(connection) => connection,
            Err(error) => {
                tracing::warn!(%error, "Не удалось принять подключение MCP");
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                continue;
            }
        };
        if clients.len() >= MAX_CLIENTS {
            continue;
        }
        let Some(id) = ids.next() else { break };
        let events = events.clone();
        let active = active.clone();
        active.send_if_modified(|ids| ids.insert(id));
        clients.spawn(async move {
            let mut access = active.subscribe();
            tokio::select! {
                biased;
                _ = access.wait_for(|ids| !ids.contains(&id)) => {}
                result = serve(stream, id, &events) => {
                    if let Err(error) = result {
                        tracing::debug!(%error, id, "Соединение MCP закрыто");
                    }
                }
            }
            active.send_if_modified(|ids| ids.remove(&id));
            if events.send(Event::Disconnected(id)).await.is_err() {
                tracing::debug!("Получатель событий MCP закрыт");
            }
        });
    }
}

async fn serve(stream: UnixStream, id: u64, events: &mpsc::Sender<Event>) -> anyhow::Result<()> {
    let mut client = BufReader::new(stream);
    events.send(Event::Connected(id)).await?;
    while let Some(bytes) = read_line(&mut client).await? {
        let (reply, response) = oneshot::channel();
        events.send(Event::Line { id, bytes, reply }).await?;
        if let Some(bytes) = response.await? {
            write_line(client.get_mut(), bytes).await?;
        }
    }
    Ok(())
}

async fn read_line(input: &mut (impl AsyncBufRead + Unpin)) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    let mut limited = input.take((MAX_LINE + 1) as u64);
    limited.read_until(b'\n', &mut bytes).await?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let terminator = bytes.pop();
    // У строки предельной длины в буфер поместился только CR из пары CRLF.
    if terminator == Some(b'\r') && input.read_u8().await? == b'\n' {
        return Ok(Some(bytes));
    }
    if terminator != Some(b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Строка MCP превышает лимит или не завершена",
        ));
    }
    if bytes.last() == Some(&b'\r') {
        bytes.pop();
    }
    Ok(Some(bytes))
}

async fn write_line(output: &mut (impl AsyncWrite + Unpin), mut bytes: Vec<u8>) -> io::Result<()> {
    if bytes.len() > MAX_LINE || bytes.contains(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Недопустимый ответ MCP",
        ));
    }
    bytes.push(b'\n');
    output.write_all(&bytes).await?;
    output.flush().await
}
