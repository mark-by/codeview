use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
};

use hyper::StatusCode;
use tokio::sync::{mpsc, oneshot, watch};
use uuid::Uuid;

use super::{Event, MAX_CLIENTS};

pub(super) struct Sessions {
    events: mpsc::Sender<Event>,
    active: watch::Sender<BTreeMap<Uuid, u64>>,
    next: AtomicU64,
}

impl Sessions {
    pub(super) fn new(events: mpsc::Sender<Event>) -> Self {
        Self {
            events,
            active: watch::Sender::new(BTreeMap::new()),
            next: AtomicU64::new(1),
        }
    }

    pub(super) async fn closed(&self) {
        self.events.closed().await;
    }

    pub(super) fn revoke(&self, id: u64) {
        self.active
            .send_modify(|map| map.retain(|_, value| *value != id));
    }

    pub(super) async fn delete(&self, key: Uuid) -> Result<(), StatusCode> {
        let permit = self.events.reserve().await.map_err(unavailable)?;
        let mut removed = None;
        self.active.send_modify(|map| removed = map.remove(&key));
        permit.send(Event::Disconnected(removed.ok_or(StatusCode::NOT_FOUND)?));
        Ok(())
    }

    pub(super) async fn open(&self) -> Result<Pending<'_>, StatusCode> {
        let permit = self.events.reserve().await.map_err(unavailable)?;
        let key = Uuid::new_v4();
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let inserted = self.active.send_if_modified(|map| {
            if map.len() >= MAX_CLIENTS {
                return false;
            }
            map.insert(key, id);
            true
        });
        if !inserted {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        permit.send(Event::Connected(id));
        Ok(Pending {
            sessions: self,
            id,
            key,
            initialized: false,
        })
    }

    pub(super) async fn send(
        &self,
        key: Uuid,
        bytes: Vec<u8>,
    ) -> Result<Option<Vec<u8>>, StatusCode> {
        let mut access = self.active.subscribe();
        let id = *access.borrow().get(&key).ok_or(StatusCode::NOT_FOUND)?;
        let (reply, response) = oneshot::channel();
        tokio::select! {
            biased;
            _ = access.wait_for(|map| !map.contains_key(&key)) => Err(StatusCode::NOT_FOUND),
            result = async {
                self.events.send(Event::Line { id, bytes, reply }).await.map_err(unavailable)?;
                response.await.map_err(unavailable)
            } => result,
        }
    }
}

fn unavailable<T>(_: T) -> StatusCode {
    StatusCode::SERVICE_UNAVAILABLE
}

// Если клиент ушёл во время initialize, не оставляем запись в списке агентов.
pub(super) struct Pending<'a> {
    sessions: &'a Sessions,
    id: u64,
    pub(super) key: Uuid,
    pub(super) initialized: bool,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if !self.initialized {
            self.sessions.revoke(self.id);
            let events = self.sessions.events.clone();
            let id = self.id;
            tokio::spawn(async move {
                if events.send(Event::Disconnected(id)).await.is_err() {
                    tracing::debug!("Получатель событий MCP закрыт");
                }
            });
        }
    }
}
