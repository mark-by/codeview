//! Сквозные контракты single-writer координатора workspace.

use std::{fmt, fs, time::Duration};

use codeview_model::{DependencyTarget, FileId, RelativePath};
use codeview_persistence::AppDirectories;
use codeview_workspace::{RevisionSnapshot, WorkspaceCoordinator, WorkspaceStatus};
use tempfile::TempDir;

#[path = "coordinator/aggregate.rs"]
mod aggregate;
#[path = "coordinator/dual.rs"]
mod dual;
#[path = "coordinator/indexing.rs"]
mod indexing;
#[path = "coordinator/markdown.rs"]
mod markdown;
#[path = "coordinator/resources.rs"]
mod resources;
#[path = "coordinator/revision.rs"]
mod revision;
#[path = "coordinator/symbol_blocks.rs"]
mod symbol_blocks;
#[path = "coordinator/sync_changes.rs"]
mod sync_changes;
#[path = "coordinator/tsx.rs"]
mod tsx;

#[derive(Debug)]
struct TestError(String);

impl fmt::Display for TestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for TestError {}

trait TestExpect<T> {
    fn test_expect(self, message: &str) -> Result<T, TestError>;
}

impl<T, E: fmt::Debug> TestExpect<T> for Result<T, E> {
    fn test_expect(self, message: &str) -> Result<T, TestError> {
        self.map_err(|error| TestError(format!("{message}: {error:?}")))
    }
}

impl<T> TestExpect<T> for Option<T> {
    fn test_expect(self, message: &str) -> Result<T, TestError> {
        self.ok_or_else(|| TestError(message.to_owned()))
    }
}

struct Fixture {
    _temp: TempDir,
    root: std::path::PathBuf,
    directories: AppDirectories,
}

impl Fixture {
    fn new() -> Result<Self, TestError> {
        let temp = TempDir::new().test_expect("временный каталог должен создаваться")?;
        let root = temp.path().join("project");
        fs::create_dir_all(root.join("src")).test_expect("fixture root должен создаваться")?;
        let directories =
            AppDirectories::from_roots(&temp.path().join("support"), &temp.path().join("cache"));
        Ok(Self {
            _temp: temp,
            root,
            directories,
        })
    }

    fn write(&self, path: &str, content: &[u8]) -> Result<(), TestError> {
        let absolute = self.root.join(path);
        if let Some(parent) = absolute.parent() {
            fs::create_dir_all(parent).test_expect("родитель fixture должен создаваться")?;
        }
        fs::write(absolute, content).test_expect("fixture file должен записываться")
    }

    async fn open(&self) -> Result<WorkspaceCoordinator, TestError> {
        WorkspaceCoordinator::open(&self.root, &self.directories)
            .await
            .test_expect("workspace должен открываться")
    }

    fn file(snapshot: &RevisionSnapshot, path: &str) -> Result<FileId, TestError> {
        Ok(FileId::new(
            snapshot.root().id(),
            RelativePath::new(path).test_expect("fixture path должен быть валидным")?,
        ))
    }
}

async fn settled(
    coordinator: &WorkspaceCoordinator,
) -> Result<std::sync::Arc<RevisionSnapshot>, TestError> {
    tokio::time::timeout(Duration::from_secs(20), coordinator.wait_for_idle())
        .await
        .test_expect("конвейер не должен зависать")?
        .test_expect("actor должен оставаться доступным")
}

fn dependency_target(
    snapshot: &RevisionSnapshot,
    source: &str,
) -> Result<DependencyTarget, TestError> {
    let source = Fixture::file(snapshot, source)?;
    snapshot
        .graph()
        .files()
        .get(&source)
        .and_then(|file| file.edges().values().next())
        .map(|dependency| dependency.target().clone())
        .test_expect("исходник должен содержать один import")
}

#[tokio::test]
async fn open_resolves_graph_and_incremental_update_matches_clean_rebuild() -> Result<(), TestError>
{
    let fixture = Fixture::new()?;
    fixture.write("src/main.js", b"import './missing.js';\n")?;
    fixture.write("src/other.js", b"export const other = 1;\n")?;
    fixture.write("src/main.cs", b"using Demo;\n")?;
    fixture.write(
        "src/first.cs",
        b"namespace Demo { public class First {} }\n",
    )?;
    fixture.write(
        "src/second.cs",
        b"namespace Demo { public class Second {} }\n",
    )?;
    fixture.write("package.json", b"{\"private\":true}\n")?;
    let coordinator = fixture.open().await?;
    let initial = settled(&coordinator).await?;
    assert!(matches!(initial.status(), WorkspaceStatus::Ready { .. }));
    assert_eq!(initial.source().len(), 6);
    assert!(initial.tree_map().rects().len() >= 3);
    assert_eq!(
        dependency_target(&initial, "src/main.js")?,
        DependencyTarget::Unresolved
    );

    let mut watched = coordinator.subscribe();
    fixture.write("src/missing.js", b"export const value = 1;\n")?;
    let incremental = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let candidate = watched.borrow_and_update().clone();
            if candidate.status().is_terminal()
                && candidate.root_revision() > initial.root_revision()
            {
                break Ok(candidate);
            }
            watched
                .changed()
                .await
                .test_expect("watcher actor должен работать")?;
        }
    })
    .await
    .test_expect("watcher не должен зависать")??;
    let missing = Fixture::file(&incremental, "src/missing.js")?;
    assert_eq!(
        dependency_target(&incremental, "src/main.js")?,
        DependencyTarget::Resolved(missing)
    );
    let other = Fixture::file(&incremental, "src/other.js")?;
    assert!(std::sync::Arc::ptr_eq(
        initial
            .graph()
            .files()
            .get(&other)
            .test_expect("исходный other.js должен существовать")?,
        incremental
            .graph()
            .files()
            .get(&other)
            .test_expect("инкрементальный other.js должен существовать")?,
    ));
    coordinator
        .shutdown()
        .await
        .test_expect("coordinator должен завершаться")?;

    let clean_coordinator = fixture.open().await?;
    let clean = settled(&clean_coordinator).await?;
    assert_eq!(clean.root(), incremental.root());
    assert_eq!(clean.graph().files(), incremental.graph().files());
    assert_eq!(
        clean.code_layout().rects(),
        incremental.code_layout().rects()
    );
    assert_eq!(clean.tree_map().rects(), incremental.tree_map().rects());
    assert_eq!(clean.cache_report().loaded(), 6);
    clean_coordinator
        .shutdown()
        .await
        .test_expect("clean coordinator должен завершаться")?;
    Ok(())
}

#[tokio::test]
async fn reconcile_replaces_edges_through_incremental_pipeline() -> Result<(), TestError> {
    let fixture = Fixture::new()?;
    fixture.write("src/main.js", b"import './store.js';\n")?;
    fixture.write("src/store.js", b"export const value = 1;\n")?;
    let coordinator = fixture.open().await?;
    settled(&coordinator).await?;

    fixture.write("src/main.js", b"import './absent.js';\n")?;
    let path = RelativePath::new("src/main.js").test_expect("путь должен быть валидным")?;
    coordinator
        .reconcile_paths(&[path])
        .await
        .test_expect("reconcile должен запускаться")?;
    let snapshot = settled(&coordinator).await?;

    assert_eq!(
        dependency_target(&snapshot, "src/main.js")?,
        DependencyTarget::Unresolved
    );
    assert_eq!(snapshot.graph().files().len(), 2);
    coordinator
        .shutdown()
        .await
        .test_expect("завершение должно работать")?;
    Ok(())
}

#[tokio::test]
async fn cancelling_stale_open_preserves_latest_operation_ownership() -> Result<(), TestError> {
    let fixture = Fixture::new()?;
    fixture.write("src/main.js", b"import './store.js';\n")?;
    fixture.write("src/store.js", b"export const value = 1;\n")?;
    let coordinator = fixture.open().await?;
    assert!(matches!(
        coordinator.snapshot().status(),
        WorkspaceStatus::Loading(_)
    ));
    let stale = coordinator
        .cancel_current()
        .test_expect("open должен быть активным")?;

    let current = coordinator
        .rescan()
        .await
        .test_expect("rescan должен запускаться")?;
    assert_ne!(stale, current);
    let snapshot = settled(&coordinator).await?;

    assert_eq!(snapshot.status().operation_id(), current);
    assert!(matches!(snapshot.status(), WorkspaceStatus::Ready { .. }));
    assert_eq!(snapshot.source().len(), 2);
    coordinator
        .shutdown()
        .await
        .test_expect("завершение должно работать")?;
    Ok(())
}

#[tokio::test]
async fn invalid_utf8_source_produces_partial_snapshot_with_valid_files() -> Result<(), TestError> {
    let fixture = Fixture::new()?;
    fixture.write("src/main.js", b"import './store.js';\n")?;
    fixture.write("src/store.js", b"export const value = 1;\n")?;
    fixture.write("src/broken.rs", &[0xff, 0xfe])?;
    let coordinator = fixture.open().await?;

    let snapshot = settled(&coordinator).await?;

    assert!(matches!(snapshot.status(), WorkspaceStatus::Partial { .. }));
    assert_eq!(snapshot.failures().len(), 1);
    let broken = Fixture::file(&snapshot, "src/broken.rs")?;
    assert_eq!(
        snapshot
            .failures()
            .first()
            .test_expect("ошибка должна быть")?
            .file(),
        Some(&broken)
    );
    assert!(matches!(
        dependency_target(&snapshot, "src/main.js")?,
        DependencyTarget::Resolved(_)
    ));
    coordinator
        .shutdown()
        .await
        .test_expect("завершение должно работать")?;
    Ok(())
}
