use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use codeview_persistence::AppDirectories;
use codeview_workspace::WorkspaceCoordinator;

use super::{Catalog, Target};

#[test]
fn path_search_uses_the_shared_inventory_after_snapshot_release() -> anyhow::Result<()> {
    use codeview_model::{RootId, RootRevision};
    use codeview_persistence::WorkspaceRoot;

    let temp = tempfile::tempdir()?;
    let root = WorkspaceRoot::new(RootId::new(), temp.path().to_owned())?;
    let files = std::collections::BTreeMap::from([("assets/Icon.png".parse()?, vec![0])]);
    let snapshot = codeview_workspace::revision_snapshot(root, files, RootRevision::INITIAL)?;
    let inventory = Arc::downgrade(snapshot.inventory());

    let index = crate::app::searching::prepare_index(&snapshot);
    drop(snapshot);

    assert!(inventory.upgrade().is_some());
    assert_eq!(
        index.paths().next().map(|(_, key)| key),
        Some("assets/icon.png")
    );
    Ok(())
}

#[tokio::test]
async fn quick_symbol_navigation_uses_the_declaring_root() -> anyhow::Result<()> {
    const TIMEOUT: Duration = Duration::from_secs(30);
    // Arrange: путь и смещение объявления совпадают, имена функций различаются.
    let temp = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(&temp.path().join("support"), &temp.path().join("cache"));
    let mut snapshots = Vec::new();
    for name in ["alpha", "bravo"] {
        let root = temp.path().join(name);
        std::fs::create_dir(&root)?;
        std::fs::write(root.join("main.rs"), format!("fn {name}() {{}}"))?;
        let workspace = WorkspaceCoordinator::open(&root, &dirs).await?;
        snapshots.push(tokio::time::timeout(TIMEOUT, workspace.wait_for_idle()).await??);
        workspace.shutdown().await?;
    }
    let second = snapshots.last().context("нет второго корня")?;
    let snapshot = codeview_workspace::combine_snapshots(&snapshots, second.root_revision())?;
    let index = crate::app::searching::prepare_index(&snapshot);
    let active = Arc::new(());
    let request = Arc::downgrade(&active);
    let catalog = Catalog::prepare(&index, &snapshot, &request).context("подготовка прервана")?;

    // Act: ищем объявление второго корня.
    let matches = catalog
        .matches("bravo", &request)
        .context("поиск прерван")?;

    // Assert: первый результат ведёт к объявлению, а не к одноимённому пути.
    let first = matches.first().context("нет совпадений")?;
    let Some(Target::Symbol { location, .. }) = catalog.target(*first) else {
        anyhow::bail!("нет объявления bravo");
    };
    assert_eq!(location.file().root(), second.root().id());
    assert_eq!(location.file().path().as_str(), "main.rs");
    assert_eq!(location.range().start().get(), 3);
    Ok(())
}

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
    let index = crate::app::searching::prepare_index(&snapshot);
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
