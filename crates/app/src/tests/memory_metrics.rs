use std::{path::PathBuf, time::Instant};

use codeview_persistence::AppDirectories;
use codeview_workspace::WorkspaceCoordinator;

use crate::app::runtime::prepare_snapshot;

#[test]
fn same_path_and_length_do_not_reuse_lines_after_edit() -> anyhow::Result<()> {
    use codeview_model::{RootId, RootRevision};
    use codeview_persistence::WorkspaceRoot;

    let temp = tempfile::tempdir()?;
    let root = WorkspaceRoot::new(RootId::new(), temp.path().to_owned())?;
    let snapshot = |text: &str, revision| {
        let files =
            std::collections::BTreeMap::from([("lib.rs".parse()?, text.as_bytes().to_vec())]);
        Ok::<_, anyhow::Error>(codeview_workspace::revision_snapshot(
            root.clone(),
            files,
            RootRevision::new(revision),
        )?)
    };
    let mut cache = crate::app::runtime::SourceCache::new();
    let before = snapshot("fn old() {}", 1)?;
    let first = crate::app::snapshot::prepare_live(&before, None, Some(&mut cache))?;

    let after = snapshot("fn new() {}", 2)?;
    let updated = crate::app::snapshot::prepare_live(&after, None, Some(&mut cache))?;

    let (id, original) = first.sources.first_key_value().expect("исходный файл");
    let current = updated.sources.get(id).expect("изменённый файл");
    assert_eq!(
        original.lines().first().expect("строка").text(),
        "fn old() {}"
    );
    assert_eq!(
        current.lines().first().expect("строка").text(),
        "fn new() {}"
    );
    Ok(())
}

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
