use std::{path::PathBuf, time::Instant};

use codeview_canvas::{CanvasScene, CanvasState, Viewport};
use codeview_graph::{FolderId, NodeId};
use codeview_persistence::AppDirectories;
use codeview_workspace::WorkspaceCoordinator;

use crate::app::runtime::prepare_snapshot;

// Привязан к конкретной внешней ревизии. Обычный набор тестов не требует её.
#[tokio::test]
#[ignore = "requires CODEVIEW_LOCKFILE_FIXTURE with the recorded weldability_fortran revision"]
async fn actual_lockfile_metrics() {
    let root = PathBuf::from(std::env::var_os("CODEVIEW_LOCKFILE_FIXTURE").unwrap());
    let storage = tempfile::tempdir().unwrap();
    let directories = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let workspace = WorkspaceCoordinator::open(&root, &directories)
        .await
        .unwrap();
    let snapshot = workspace.wait_for_idle().await.unwrap();
    let start = Instant::now();
    let prepared = prepare_snapshot(&snapshot).unwrap();
    println!(
        "snapshot files={} prepared in {:?}",
        snapshot.source().len(),
        start.elapsed()
    );
    let locks = [
        ("core/Cargo.lock", 5_669, 250, 999., 5_199.84),
        ("web/package-lock.json", 531_137, 14_677, 999., 303_838.74),
        ("web/src-tauri/Cargo.lock", 134_551, 5_541, 999., 114_723.54),
    ];
    check_documents(&prepared, &locks);
    // Viewport вмещает весь набор прямоугольников, без создания GPUI-элементов.
    let viewport = Viewport::new(1_000_000., 1_000_000.);
    let mut scene = CanvasScene::new(prepared.graph, prepared.sources, viewport).unwrap();
    let mut state = CanvasState::default();
    for path in [
        "core",
        "web",
        "web/src-tauri",
        "web/src-tauri/src",
        "web/src-tauri/src/optimization",
        "web/src-tauri/src/optimization/scheme",
        "web/src-tauri/src/optimization/scheme/storage",
    ] {
        state
            .expansion_mut()
            .expand(FolderId::new(snapshot.root().id(), path.parse().unwrap()));
    }
    scene.refresh(&state, viewport).unwrap();
    let anchors = [
        ("web/src-tauri/src/optimization.rs", 415, 8_615.34),
        (
            "web/src-tauri/src/optimization/scheme/request.rs",
            230,
            4_785.84,
        ),
        (
            "web/src-tauri/src/optimization/scheme/storage/engineering.rs",
            229,
            4_765.14,
        ),
    ];
    for (path, rows, width, height) in locks
        .map(|(p, _, r, w, h)| (p, r, w, h))
        .into_iter()
        .chain(anchors.map(|(p, r, h)| (p, r, 999., h)))
    {
        let node = scene
            .snapshot()
            .nodes()
            .iter()
            .find(|node| matches!(node.id(), NodeId::File(file) if file.path().as_str() == path))
            .unwrap();
        let bounds = node.bounds();
        let text = std::fs::read_to_string(root.join(path)).unwrap();
        assert_eq!(text.lines().count(), rows);
        println!(
            "{path}: {rows} rows, {} × {}",
            bounds.width(),
            bounds.height()
        );
        assert_eq!((bounds.width(), bounds.height()), (width, height));
    }
    workspace.shutdown().await.unwrap();
}

fn check_documents(
    prepared: &crate::app::runtime::PreparedSnapshot,
    locks: &[(&str, usize, usize, f32, f32); 3],
) {
    let lock_paths: Vec<_> = prepared
        .sources
        .keys()
        .map(|file| file.path().as_str())
        .filter(|path| {
            matches!(
                path.rsplit('/').next(),
                Some("Cargo.lock" | "package-lock.json" | ".package-lock.json")
            )
        })
        .collect();
    assert_eq!(lock_paths, locks.map(|(path, ..)| path));
    for (path, bytes, rows, ..) in *locks {
        let (file, source) = prepared
            .sources
            .iter()
            .find(|(file, _)| file.path().as_str() == path)
            .unwrap();
        let document = prepared
            .documents
            .get(file)
            .expect("prepared full document");
        assert_eq!(document.len(), bytes);
        assert_eq!(source.lines().len(), rows);
        for (line, expected) in source.lines().iter().zip(document.lines()) {
            assert_eq!(
                line.spans()
                    .iter()
                    .map(codeview_canvas::SourceSpan::text)
                    .collect::<String>(),
                expected
            );
        }
    }
}
