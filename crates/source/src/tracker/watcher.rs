use std::{collections::BTreeSet, fmt, path::Path, sync::Arc};

use codeview_model::RelativePath;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::Mutex;
use tokio::sync::Notify;

use super::scan::{is_git_metadata, relative_path};
use crate::SourceError;

#[derive(Debug, Default)]
struct QueueState {
    paths: BTreeSet<RelativePath>,
    rescan_required: bool,
    errors: Vec<SourceError>,
}

#[derive(Debug, Default)]
pub(super) struct DirtyBatch {
    pub(super) paths: BTreeSet<RelativePath>,
    pub(super) rescan_required: bool,
}

#[derive(Debug, Clone)]
pub(super) struct DirtyQueue {
    root: Arc<Path>,
    state: Arc<Mutex<QueueState>>,
    signal: Arc<Notify>,
}

impl DirtyQueue {
    pub(super) fn new(root: &Path) -> Self {
        Self {
            root: Arc::from(root),
            state: Arc::new(Mutex::new(QueueState::default())),
            signal: Arc::new(Notify::new()),
        }
    }

    pub(super) fn drain(&self) -> Result<DirtyBatch, SourceError> {
        let mut state = self.state.lock();
        if let Some(error) = state.errors.pop() {
            return Err(error);
        }
        Ok(DirtyBatch {
            paths: std::mem::take(&mut state.paths),
            rescan_required: std::mem::take(&mut state.rescan_required),
        })
    }

    pub(super) async fn wait(&self) {
        loop {
            let notified = self.signal.notified();
            let ready = {
                let state = self.state.lock();
                state.rescan_required || !state.paths.is_empty() || !state.errors.is_empty()
            };
            if ready {
                return;
            }
            notified.await;
        }
    }

    fn record(&self, event: notify::Event) {
        for path in event.paths {
            self.record_path(&path);
        }
        self.signal.notify_one();
    }

    fn record_path(&self, path: &Path) {
        if path == self.root.as_ref() {
            self.state.lock().rescan_required = true;
            return;
        }
        match relative_path(self.root.as_ref(), path) {
            Ok(relative) if !is_git_metadata(&relative) => {
                let mut state = self.state.lock();
                if is_ignore_file(&relative) {
                    state.rescan_required = true;
                } else {
                    state.paths.insert(relative);
                }
            }
            Ok(_) => {}
            Err(error) => self.state.lock().errors.push(error),
        }
    }

    fn fail(&self, error: notify::Error) {
        self.state.lock().errors.push(SourceError::Watch(error));
        self.signal.notify_one();
    }
}

pub(super) struct RootWatcher {
    _watcher: RecommendedWatcher,
}

impl RootWatcher {
    pub(super) fn start(queue: &DirtyQueue) -> Result<Self, SourceError> {
        let root = Arc::clone(&queue.root);
        let callback_queue = queue.clone();
        let mut watcher =
            notify::recommended_watcher(move |result: Result<notify::Event, notify::Error>| {
                match result {
                    Ok(event) => callback_queue.record(event),
                    Err(error) => callback_queue.fail(error),
                }
            })?;
        watcher.watch(root.as_ref(), RecursiveMode::Recursive)?;
        Ok(Self { _watcher: watcher })
    }
}

impl fmt::Debug for RootWatcher {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("RootWatcher { active }")
    }
}

pub(super) fn is_ignore_file(path: &RelativePath) -> bool {
    !is_git_metadata(path)
        && matches!(
            Path::new(path.as_str())
                .file_name()
                .and_then(|name| name.to_str()),
            Some(".gitignore" | ".ignore")
        )
}

#[cfg(test)]
mod tests {
    use std::task::{Context, Poll, Waker};

    use futures::Future;
    use notify::{Event, EventKind};
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn record_path_classifies_and_coalesces_events() {
        // Given: очередь корня и события разных областей.
        let temp = TempDir::new().expect("временный каталог должен создаваться");
        let queue = DirtyQueue::new(temp.path());
        let file = temp.path().join("nested/main.rs");
        let outside = temp
            .path()
            .parent()
            .expect("у временного корня есть parent")
            .join("outside.rs");

        // When: callback нормализует повторные, ignore, root и outside paths.
        queue.record_path(temp.path());
        queue.record_path(&file);
        queue.record_path(&file);
        queue.record_path(&temp.path().join(".gitignore"));
        let batch = queue.drain().expect("valid paths не содержат ошибку");
        queue.record_path(&temp.path().join(".git/info/exclude"));
        queue.record_path(&temp.path().join("nested/.git/.gitignore"));
        let git_batch = queue.drain().expect("Git metadata не создаёт ошибку");
        queue.record_path(&outside);

        // Then: файл коалесцируется, ignore требует rescan, outside даёт typed error.
        assert!(batch.rescan_required);
        assert_eq!(batch.paths.len(), 1);
        assert!(git_batch.paths.is_empty() && !git_batch.rescan_required);
        assert!(
            batch
                .paths
                .contains(&RelativePath::new("nested/main.rs").expect("путь валиден"))
        );
        assert!(matches!(queue.drain(), Err(SourceError::OutsideRoot(_))));
    }

    #[test]
    fn wait_wakes_after_subscribed_event() {
        // Given: future уже подписана на очередь и ещё не готова.
        let temp = TempDir::new().expect("временный каталог должен создаваться");
        let queue = DirtyQueue::new(temp.path());
        let mut waiting = Box::pin(queue.wait());
        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(waiting.as_mut().poll(&mut context), Poll::Pending);

        // When: watcher доставляет событие после подписки.
        queue.record(Event::new(EventKind::Any).add_path(temp.path().join("main.rs")));

        // Then: ожидание завершается без таймера и polling.
        assert_eq!(waiting.as_mut().poll(&mut context), Poll::Ready(()));
    }
}
