use std::{
    collections::HashMap,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::{
    process::{Child, Command},
    sync::{Mutex, oneshot},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;

use super::{
    RequestError, TransportError,
    rpc::{RpcRequest, decode_response, outgoing},
    server_io::{PendingMap, WorkspaceReady, Writer, spawn_reader, spawn_stderr},
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const EXIT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub(super) struct Transport {
    next_id: AtomicU64,
    pending: PendingMap,
    writer: Arc<Writer>,
    child: Mutex<Child>,
    reader: JoinHandle<()>,
    stderr: JoinHandle<()>,
    scratch: Mutex<Option<tempfile::TempDir>>,
}

impl Transport {
    pub(crate) fn spawn(
        mut command: Command,
        root: &std::path::Path,
        scratch: Option<tempfile::TempDir>,
    ) -> Result<(Self, WorkspaceReady), TransportError> {
        let mut child = command
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let stdin = child.stdin.take().ok_or(TransportError::PipeUnavailable)?;
        let stdout = child.stdout.take().ok_or(TransportError::PipeUnavailable)?;
        let stderr = child.stderr.take().ok_or(TransportError::PipeUnavailable)?;
        let writer = Arc::new(Writer::new(stdin));
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let (reader, workspace_ready) =
            spawn_reader(stdout, Arc::clone(&pending), Arc::clone(&writer));
        let stderr = spawn_stderr(stderr);
        Ok((
            Self {
                next_id: AtomicU64::new(1),
                pending,
                writer,
                child: Mutex::new(child),
                reader,
                stderr,
                scratch: Mutex::new(scratch),
            },
            workspace_ready,
        ))
    }

    pub(crate) async fn request<P, R>(&self, request: RpcRequest<'_, P>) -> Result<R, RequestError>
    where
        P: Serialize,
        R: DeserializeOwned,
    {
        let (method, params, cancellation) = request.into_parts();
        if cancellation.is_cancelled() {
            return Err(RequestError::Cancelled);
        }
        let params = serde_json::to_value(params)?;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, mut receiver) = oneshot::channel();
        self.pending.lock().await.insert(id, sender);
        let message = outgoing(Some(id), method, params);
        if let Err(error) = self.writer.send(message).await {
            self.pending.lock().await.remove(&id);
            return Err(error.into());
        }
        let timeout = tokio::time::sleep(REQUEST_TIMEOUT);
        tokio::pin!(timeout);
        let response = tokio::select! {
            biased;
            () = cancellation.cancelled() => {
                self.abort(id).await;
                return Err(RequestError::Cancelled);
            }
            () = &mut timeout => {
                self.abort(id).await;
                return Err(RequestError::Timeout);
            }
            response = &mut receiver => response,
        };
        let value = match response {
            Ok(result) => result?,
            Err(_) => return Err(RequestError::Closed),
        };
        decode_response(method, &value)
    }

    pub(crate) async fn notify<P: Serialize>(
        &self,
        method: &str,
        params: P,
    ) -> Result<(), TransportError> {
        let params = serde_json::to_value(params)?;
        self.writer.send(outgoing(None, method, params)).await
    }

    pub(crate) async fn shutdown(&self) -> Result<(), RequestError> {
        let result = self.graceful_shutdown().await;
        if result.is_err() {
            let mut child = self.child.lock().await;
            if let Err(error) = child.kill().await {
                tracing::warn!(%error, "не удалось остановить language server");
            }
        }
        self.reader.abort();
        self.stderr.abort();
        let scratch = self.scratch.lock().await.take();
        if let Some(dir) = scratch {
            match tokio::task::spawn_blocking(move || dir.close()).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    tracing::warn!(%error, "Не удалось удалить временные файлы Rust LSP");
                }
                Err(error) => tracing::warn!(%error, "Прервана очистка временных файлов Rust LSP"),
            }
        }
        result
    }

    async fn graceful_shutdown(&self) -> Result<(), RequestError> {
        let cancellation = CancellationToken::new();
        self.request::<_, Value>(RpcRequest::new("shutdown", Value::Null, &cancellation))
            .await?;
        self.notify("exit", Value::Null).await?;
        let mut child = self.child.lock().await;
        match tokio::time::timeout(EXIT_TIMEOUT, child.wait()).await {
            Ok(status) => {
                let status = status.map_err(TransportError::from)?;
                if status.success() {
                    Ok(())
                } else {
                    Err(RequestError::Closed)
                }
            }
            Err(_) => Err(RequestError::Timeout),
        }
    }

    async fn abort(&self, id: u64) {
        self.pending.lock().await.remove(&id);
        let message = json!({
            "jsonrpc": "2.0",
            "method": "$/cancelRequest",
            "params": {"id": id},
        });
        if let Err(error) = self.writer.send(message).await {
            tracing::warn!(%error, "не удалось отправить отмену JSON-RPC");
        }
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        self.reader.abort();
        self.stderr.abort();
    }
}
