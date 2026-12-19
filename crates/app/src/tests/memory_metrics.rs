use std::{path::PathBuf, time::Instant};

use codeview_persistence::AppDirectories;
use codeview_workspace::WorkspaceCoordinator;

use crate::app::runtime::prepare_snapshot;

// Запускаем отдельно под /usr/bin/time -l, чтобы получить пик RSS одного проекта.
#[tokio::test]
#[ignore = "Укажите каталог большого проекта в CODEVIEW_MEMORY_FIXTURE"]
async fn prepared_snapshot_metrics() -> anyhow::Result<()> {
    let root = PathBuf::from(std::env::var("CODEVIEW_MEMORY_FIXTURE")?);
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let workspace = WorkspaceCoordinator::open(&root, &dirs).await?;
    let snapshot = workspace.wait_for_idle().await?;

    let start = Instant::now();
    let prepared = prepare_snapshot(&snapshot)?;
    let elapsed = start.elapsed();

    let mut bytes = 0_usize;
    for source in snapshot.source().files() {
        let Ok(text) = std::str::from_utf8(source.content()) else {
            continue;
        };
        let file = source.metadata().id();
        assert_eq!(prepared.documents.get(file).map(AsRef::as_ref), Some(text));
        bytes = bytes.saturating_add(text.len());
    }
    assert!(bytes > 0);
    println!(
        "documents={} bytes={bytes} prepare_ms={}",
        prepared.documents.len(),
        elapsed.as_millis()
    );
    workspace.shutdown().await?;
    Ok(())
}
