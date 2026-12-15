use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use codeview_persistence::AppDirectories;
use codeview_search::SearchIndex;
use codeview_workspace::WorkspaceCoordinator;

use super::Catalog;

#[tokio::test]
#[ignore = "Требуется CODEVIEW_LOCKFILE_FIXTURE с проектом weldability_fortran"]
async fn quick_large_inventory() -> anyhow::Result<()> {
    let root = std::env::var("CODEVIEW_LOCKFILE_FIXTURE")?;
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let workspace = WorkspaceCoordinator::open(std::path::Path::new(&root), &dirs).await?;
    let snapshot = workspace.wait_for_idle().await?;
    let index = SearchIndex::from_snapshot(snapshot.source()).with_inventory(snapshot.inventory());
    let active = Arc::new(());
    let request = Arc::downgrade(&active);
    let start = Instant::now();
    let catalog = Catalog::prepare(&index, &snapshot, &request).context("подготовка прервана")?;
    println!(
        "quick prepare={:?} files={} candidates={}",
        start.elapsed(),
        snapshot.inventory().len(),
        catalog.0.len()
    );
    for query in ["i", "initial_hydrogen.rs", "inlhdrs"] {
        let start = Instant::now();
        let rows = catalog.matches(query, &request).context("поиск прерван")?;
        println!(
            "quick match={query} elapsed={:?} rows={}",
            start.elapsed(),
            rows.len()
        );
        assert!(rows.iter().any(|&ix| matches!(catalog.target(ix), Some(super::Target::Path(path)) if path.path().as_str().ends_with("initial_hydrogen.rs"))));
    }
    cancelled("prepare", |token| {
        Catalog::prepare(&index, &snapshot, token).is_none()
    });
    cancelled("match", |token| {
        catalog.matches("initial_hydrogen.rs", token).is_none()
    });
    Ok(())
}

fn cancelled(label: &str, run: impl FnOnce(&std::sync::Weak<()>) -> bool) {
    std::thread::scope(|scope| {
        let active = Arc::new(());
        let request = Arc::downgrade(&active);
        scope.spawn(move || {
            std::thread::sleep(Duration::from_millis(10));
            drop(active);
        });
        let start = Instant::now();
        assert!(run(&request));
        println!("quick cancelled={label} elapsed={:?}", start.elapsed());
    });
}
