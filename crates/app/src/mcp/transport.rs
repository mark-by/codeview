use std::{convert::Infallible, net::Ipv4Addr, sync::Arc, time::Duration};

use hyper::{server::conn::http1, service::service_fn};
use hyper_util::rt::TokioIo;
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
    task::{JoinHandle, JoinSet},
};
use uuid::Uuid;

mod endpoint;
mod sessions;
#[cfg(test)]
mod tests;

use sessions::Sessions;

const MAX_CLIENTS: usize = 16;
const MAX_CONNECTIONS: usize = 64;

#[derive(Debug)]
pub(super) enum Event {
    Connected(u64),
    Line {
        id: u64,
        bytes: Vec<u8>,
        reply: oneshot::Sender<Option<Vec<u8>>>,
    },
    Disconnected(u64),
}

pub(super) struct Server {
    endpoint: Arc<Endpoint>,
    listener: JoinHandle<()>,
}

struct Endpoint {
    host: String,
    authorization: String,
    sessions: Sessions,
}

impl Server {
    pub(crate) fn start(events: mpsc::Sender<Event>) -> anyhow::Result<Self> {
        let socket = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        Self::listen(socket, events)
    }

    fn listen(socket: std::net::TcpListener, events: mpsc::Sender<Event>) -> anyhow::Result<Self> {
        socket.set_nonblocking(true)?;
        let endpoint = Arc::new(Endpoint {
            host: socket.local_addr()?.to_string(),
            authorization: format!("Bearer {}", Uuid::new_v4()),
            sessions: Sessions::new(events),
        });
        let socket = TcpListener::from_std(socket)?;
        let listener = tokio::spawn(accept(socket, Arc::clone(&endpoint)));
        Ok(Self { endpoint, listener })
    }

    pub(crate) fn url(&self) -> String {
        format!("http://{}/mcp", self.endpoint.host)
    }

    pub(crate) fn authorization(&self) -> String {
        self.endpoint.authorization.clone()
    }

    pub(crate) fn disconnect(&self, id: u64) {
        self.endpoint.sessions.revoke(id);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.listener.abort();
    }
}

async fn accept(socket: TcpListener, endpoint: Arc<Endpoint>) {
    let mut connections = JoinSet::new();
    loop {
        let incoming = tokio::select! {
            biased;
            () = endpoint.sessions.closed() => break,
            Some(result) = connections.join_next(), if !connections.is_empty() => {
                if let Err(error) = result {
                    tracing::warn!(%error, "Ошибка задачи HTTP-клиента MCP");
                }
                continue;
            }
            incoming = socket.accept() => incoming,
        };
        match incoming {
            Ok((stream, _)) if connections.len() < MAX_CONNECTIONS => {
                connections.spawn(serve(stream, Arc::clone(&endpoint)));
            }
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(%error, "Не удалось принять подключение MCP");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

async fn serve(stream: TcpStream, endpoint: Arc<Endpoint>) {
    let service =
        service_fn(|request| async { Ok::<_, Infallible>(endpoint.handle(request).await) });
    // Сессия MCP не зависит от времени жизни отдельного HTTP-соединения.
    let connection = http1::Builder::new()
        .keep_alive(false)
        .serve_connection(TokioIo::new(stream), service);
    match tokio::time::timeout(Duration::from_secs(30), connection).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::debug!(%error, "Соединение MCP закрыто"),
        Err(_) => tracing::debug!("Истекло время HTTP-запроса MCP"),
    }
}
