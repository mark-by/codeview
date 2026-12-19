use std::{sync::Arc, time::Duration};

use codeview_canvas::{
    Camera, CanvasContent, CanvasDelta, CanvasMode, CanvasPoint, CanvasState, CanvasVisibility,
    SourceExcerpt, Viewport,
};
use codeview_graph::{ByteSize, FileGraph, GraphDelta, StaticGraph};
use codeview_model::{
    ByteOffset, FileId, GraphRevision, Location, RelativePath, RootId, SymbolId, TextRange,
};
use codeview_persistence::{
    AppDirectories, DiffStyle, WorkspaceMode, WorkspaceRoot, WorkspaceSettings, WorkspaceStore,
};
use codeview_symbols::{SelectedSymbol, SelectionMode};
use gpui_kit::{
    AppContext as _, Entity, HeadlessAppContext, NoopTextSystem, assets::AllAssets, px, size,
};

use crate::app::{
    git_lines::Repository,
    runtime::{WorkspaceRuntime, open_workspace, prepare_snapshot},
    shell::CodeView,
    symbols::SymbolClass,
    test_support::open_headless_window,
};

fn restart_view(storage: &tempfile::TempDir) -> (HeadlessAppContext, Entity<CodeView>) {
    let directories = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut app =
        HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(AllAssets));
    app.update(|cx| {
        gpui_kit::init(cx);
        crate::install_theme(cx);
        crate::bind_keys(cx);
    });
    let (_, view) = open_headless_window(&mut app, size(px(1280.), px(900.)), |window, cx| {
        cx.new(|cx| {
            let mut view = CodeView::new((window, cx), directories, None);
            // Тест сам публикует снимок. Ответ пустого старта не должен сбрасывать холст.
            view.open_task = None;
            view.workspace_load.opening = false;
            view
        })
    });
    (app, view)
}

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
fn restart_camera_survives_async_projection() -> anyhow::Result<()> {
    let workspace = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let main_file = workspace.path().join("main.rs");
    std::fs::write(&main_file, "fn old() {}\n")?;
    Repository::run_fixture_command(workspace.path(), &["init", "-q"]);
    Repository::run_fixture_command(workspace.path(), &["add", "--all"]);
    Repository::run_fixture_command(workspace.path(), &["commit", "-qm", "base"]);
    std::fs::write(&main_file, "fn main() {}\n")?;
    let source_directories = AppDirectories::from_roots(
        &storage.path().join("source-support"),
        &storage.path().join("source-cache"),
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (root, prepared) = runtime.block_on(async {
        let opened = open_workspace(Some(workspace.path().to_path_buf()), source_directories)
            .await?
            .ok_or_else(|| anyhow::anyhow!("корень должен открыться"))?;
        let snapshot =
            tokio::time::timeout(Duration::from_secs(5), opened.coordinator.wait_for_idle())
                .await??;
        let prepared = prepare_snapshot(&snapshot)?;
        Arc::try_unwrap(opened.coordinator)
            .map_err(|_| anyhow::anyhow!("координатор остался занят"))?
            .shutdown()
            .await?;
        Ok::<_, anyhow::Error>((snapshot.root().clone(), prepared))
    })?;
    let saved_offset = CanvasDelta::new(-688.5, 40.25);
    let saved_zoom = 1.0_f32;
    let file = FileId::new(root.id(), RelativePath::new("main.rs")?);
    let mut settings = WorkspaceSettings::new(root);
    let comparison = &mut settings.filters_mut().comparison;
    comparison.visible = true;
    comparison.style = DiffStyle::Split;
    settings.set_camera(codeview_persistence::Camera::new(
        f64::from(saved_offset.x()),
        f64::from(saved_offset.y()),
        f64::from(saved_zoom),
    )?);
    let (mut app, view) = restart_view(&storage);

    app.update(|cx| {
        view.update(cx, |view, cx| {
            view.settings = Some(settings.clone());
            view.last_persisted = Some(settings);
            view.workspace_load.restore_view = true;
            view.publish_snapshot(prepared, cx);
        });
        let canvas = view.read(cx).canvas.read(cx);
        assert!(canvas.is_projecting());
        assert_eq!(canvas.mode(), CanvasMode::Graph);
        assert_eq!(canvas.state().camera().offset(), saved_offset);
    });
    app.run_until_parked();

    app.update(|cx| {
        let canvas = view.read(cx).canvas.read(cx);
        assert!(!canvas.is_projecting());
        assert_eq!(canvas.diff_options().mode, codeview_canvas::DiffMode::Split);
        assert!(canvas.base_source_excerpt(&file).is_some());
        assert_eq!(canvas.state().camera().offset(), saved_offset);
        assert_eq!(
            canvas.state().camera().zoom().to_bits(),
            saved_zoom.to_bits()
        );
    });
    Ok(())
}

#[test]
fn base_answer_reports_an_unavailable_target_after_projection() -> anyhow::Result<()> {
    let root = RootId::new();
    let hidden = RelativePath::new("hidden.rs")?;
    let hidden_file = FileId::new(root, hidden.clone());
    let missing_file = FileId::new(root, RelativePath::new("missing.rs")?);
    let text = "fn value() {}\n";
    let mut delta = GraphDelta::default();
    delta.set_file(
        hidden_file.clone(),
        FileGraph::new(ByteSize::new(14), std::collections::BTreeMap::new()),
    );
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta)?;
    let content = CanvasContent::new(
        Arc::new(graph),
        [(hidden_file.clone(), Arc::new(SourceExcerpt::new(text)))].into(),
        std::collections::BTreeSet::new(),
    );
    let visibility = CanvasVisibility::new(&[hidden].into(), false);
    let range = TextRange::new(ByteOffset::new(3), ByteOffset::new(8))?;
    let origin = SymbolId::new(hidden_file.clone(), vec!["value".into()])?;
    let selected = SelectedSymbol::new(origin.clone(), range.start());

    for file in [hidden_file, missing_file] {
        let storage = tempfile::tempdir()?;
        let (mut app, view) = restart_view(&storage);
        let location = Location::new(file, range);
        app.update(|cx| {
            view.update(cx, |view, cx| {
                view.symbols.select(
                    (selected.clone(), SymbolClass::Function),
                    SelectionMode::Replace,
                );
                view.canvas.update(cx, |canvas, cx| {
                    canvas.set_content(content.clone(), cx);
                    canvas
                        .update_selection(|selection| selection.replace_symbol(origin.clone()), cx);
                    assert!(canvas.reveal_base_answer_location(&location, cx));
                    canvas.set_visibility(visibility.clone(), cx);
                });
            });
        });
        app.run_until_parked();

        app.update(|cx| {
            let view = view.read(cx);
            assert!(!view.canvas.read(cx).has_navigation_highlight());
            let path = location.file().path().as_str();
            assert!(
                view.symbol_error
                    .as_ref()
                    .is_some_and(|error| error.as_ref().contains(path)),
                "Переход к {path} завершился без сообщения о цели",
            );
            assert_eq!(view.symbols.current_symbol(), Some(&selected));
        });
    }
    Ok(())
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
