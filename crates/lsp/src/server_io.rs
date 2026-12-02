use std::{collections::HashMap, sync::Arc, time::Duration};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{ChildStderr, ChildStdin, ChildStdout},
    sync::{Mutex, oneshot},
    task::JoinHandle,
};

use crate::{LspError, RequestError, TransportError, framing::read_frame, framing::write_frame};

const IO_TIMEOUT: Duration = Duration::from_secs(30);
type Pending = oneshot::Sender<Result<Value, RequestError>>;
pub(crate) type PendingMap = Arc<Mutex<HashMap<u64, Pending>>>;
pub(crate) type WorkspaceReady = oneshot::Receiver<Result<(), LspError>>;

#[derive(Debug)]
pub(crate) struct Writer {
    stdin: Mutex<ChildStdin>,
}

impl Writer {
    pub(crate) fn new(stdin: ChildStdin) -> Self {
        Self {
            stdin: Mutex::new(stdin),
        }
    }

    pub(crate) async fn send(&self, message: Value) -> Result<(), TransportError> {
        let write = async {
            let mut stdin = self.stdin.lock().await;
            write_frame(&mut *stdin, &message).await
        };
        match tokio::time::timeout(IO_TIMEOUT, write).await {
            Ok(result) => result,
            Err(_) => Err(TransportError::Io(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "language server write timed out",
            ))),
        }
    }
}

pub(crate) fn spawn_reader(
    stdout: ChildStdout,
    pending: PendingMap,
    writer: Arc<Writer>,
) -> (JoinHandle<()>, WorkspaceReady) {
    let (ready, workspace_ready_rx) = oneshot::channel();
    let task = tokio::spawn(async move {
        let mut reader = BufReader::new(stdout);
        let mut ready = Some(ready);
        loop {
            match read_frame(&mut reader).await {
                Ok(Some(message)) => {
                    if ready.is_some()
                        && let Some(status) = workspace_status(&message)
                        && let Some(sender) = ready.take()
                        && sender.send(status).is_err()
                    {
                        tracing::debug!("получатель готовности workspace уже завершён");
                    }
                    route(message, &pending, &writer).await;
                }
                Ok(None) => break,
                Err(error) => {
                    tracing::warn!(%error, "language server reader остановлен");
                    break;
                }
            }
        }
        let mut pending = pending.lock().await;
        for (_, sender) in pending.drain() {
            if let Err(error) = sender.send(Err(RequestError::Closed)) {
                tracing::debug!(?error, "получатель JSON-RPC уже завершён");
            }
        }
    });
    (task, workspace_ready_rx)
}

pub(crate) fn spawn_stderr(stderr: ChildStderr) -> JoinHandle<()> {
    tokio::spawn(read_stderr(BufReader::new(stderr)))
}

fn workspace_status(message: &Value) -> Option<Result<(), LspError>> {
    if message.get("id").is_some()
        || message.get("method").and_then(Value::as_str) != Some("experimental/serverStatus")
        || message
            .pointer("/params/quiescent")
            .and_then(Value::as_bool)
            != Some(true)
    {
        return None;
    }
    let health = message.pointer("/params/health")?.as_str()?;
    Some(match health {
        "ok" => Ok(()),
        "warning" | "error" => Err(LspError::RustWorkspaceUnavailable {
            message: message
                .pointer("/params/message")
                .and_then(Value::as_str)
                .unwrap_or(health)
                .to_owned(),
        }),
        _ => return None,
    })
}

async fn route(message: Value, pending: &PendingMap, writer: &Writer) {
    let id = message.get("id").and_then(Value::as_u64);
    if let Some(id) = id {
        if message.get("method").is_some() {
            let response = json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": -32601, "message": "method is not supported by CodeView"},
            });
            if let Err(error) = writer.send(response).await {
                tracing::warn!(%error, "не удалось ответить language server");
            }
            return;
        }
        let sender = pending.lock().await.remove(&id);
        if let Some(sender) = sender {
            if let Err(error) = sender.send(Ok(message)) {
                tracing::debug!(?error, "получатель JSON-RPC уже завершён");
            }
        }
    }
}

async fn read_stderr(mut reader: BufReader<ChildStderr>) {
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line).await {
            Ok(0) => break,
            Ok(_) => tracing::warn!(message = %line.trim_end(), "language server stderr"),
            Err(error) => {
                tracing::warn!(%error, "language server stderr reader остановлен");
                break;
            }
        }
    }
}
