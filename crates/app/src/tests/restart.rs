use codeview_canvas::{Camera, CanvasDelta, CanvasPoint, CanvasState, Viewport};
use codeview_model::RootId;
use codeview_persistence::{
    AppDirectories, WorkspaceMode, WorkspaceRoot, WorkspaceSettings, WorkspaceStore,
};

use crate::app::{
    runtime::{WorkspaceRuntime, open_workspace, prepare_snapshot},
    shell::CodeView,
};

#[tokio::test]
async fn two_file_workspace_retains_geometry_and_edges_on_restart() -> anyhow::Result<()> {
    let workspace = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    std::fs::write(workspace.path().join("main.rs"), "mod util;\n")?;
    std::fs::write(workspace.path().join("util.rs"), "pub fn run() {}\n")?;
    let directories = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut root_id = None;
    for (root, expected_hits) in [(Some(workspace.path().to_path_buf()), 0), (None, 2)] {
        let opened = open_workspace(root, directories.clone())
            .await?
            .ok_or_else(|| anyhow::anyhow!("корень должен открыться"))?;
        let snapshot = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            opened.coordinator.wait_for_idle(),
        )
        .await??;
        let id = snapshot.root().id();
        assert_eq!(*root_id.get_or_insert(id), id);
        assert_eq!(snapshot.cache_report().loaded(), expected_hits);
        let prepared = prepare_snapshot(&snapshot)?;
        let viewport = Viewport::new(1024.0, 768.0);
        let mut scene =
            codeview_canvas::CanvasScene::new(prepared.graph, prepared.sources, viewport)?;
        let mut state = CanvasState::default();
        assert!(
            state
                .camera_mut()
                .fit_to(scene.snapshot().content(), viewport)
        );
        scene.refresh(&state, viewport)?;
        assert_eq!(scene.snapshot().nodes().len(), 2);
        assert_eq!(scene.snapshot().edges().len(), 1);
        std::sync::Arc::try_unwrap(opened.coordinator)
            .map_err(|_| anyhow::anyhow!("coordinator остался занят"))?
            .shutdown()
            .await?;
    }
    Ok(())
}

#[test]
fn restored_camera_replaces_fit_and_is_idempotent() {
    let mut camera = Camera::default();
    assert!(camera.zoom_by(1.875));
    assert!(camera.pan_by(CanvasDelta::new(32.0, 234.0)));
    let saved = codeview_persistence::Camera::new(-688.5, 40.25, 1.0).expect("сохранённая камера");
    let anchor = CanvasPoint::new(512.0, 384.0);

    for _ in 0..2 {
        CodeView::restore_camera(&mut camera, saved, anchor);

        assert_eq!(camera.offset(), CanvasDelta::new(-688.5, 40.25));
        assert_eq!(camera.zoom().to_bits(), 1.0_f32.to_bits());
    }
}

#[test]
fn closing_runtime_preserves_latest_view_settings() {
    let workspace = tempfile::tempdir().expect("временный проект");
    let storage = tempfile::tempdir().expect("изолированное хранилище");
    let directories = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let root = WorkspaceRoot::new(RootId::new(), workspace.path().to_path_buf())
        .expect("абсолютный путь проекта");
    let mut settings = WorkspaceSettings::new(root);
    let runtime = WorkspaceRuntime::new(directories.clone());

    for pan in 0..32 {
        settings.set_camera(
            codeview_persistence::Camera::new(f64::from(pan), 40.25, 1.0)
                .expect("камера промежуточного кадра"),
        );
        runtime.persist(settings.clone()).expect("сохранение кадра");
    }
    settings.set_mode(WorkspaceMode::TreeMap);
    runtime
        .persist(settings.clone())
        .expect("сохранение Tree map");
    drop(runtime);

    let restored = WorkspaceStore::open(&directories)
        .expect("открытие хранилища после закрытия")
        .load()
        .expect("чтение сохранённых настроек");
    assert_eq!(restored, Some(settings));
}
