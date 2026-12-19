use std::{fs, path::Path, sync::Arc};

use codeview_canvas::{CanvasMode, CanvasScene, CanvasState, Viewport};
use codeview_graph::NodeId;
use codeview_persistence::AppDirectories;
use codeview_workspace::WorkspaceStatus;

use crate::app::runtime::{open_workspace, prepare_snapshot};

mod dual;
mod dual_ui;
mod file_tree;
mod git_fixture;
mod git_lines;
mod lockfile_metrics;
mod lsp_real;
mod lsp_sync;
mod lsp_workflow;
mod memory_metrics;
mod overview;
mod restart;
mod symbol_targets;
mod symbols;

fn fixture(root: &Path) {
    fs::create_dir_all(root.join("src")).expect("create Rust fixture directory");
    fs::create_dir_all(root.join("web")).expect("create JavaScript fixture directory");
    fs::write(
        root.join("src/main.rs"),
        "mod util;\nfn main() { util::run(); }\n",
    )
    .expect("write Rust entrypoint");
    fs::write(root.join("src/util.rs"), "pub fn run() {}\n").expect("write Rust module");
    fs::write(
        root.join("web/main.js"),
        "import { run } from './util.js';\nrun();\n",
    )
    .expect("write JavaScript entrypoint");
    fs::write(root.join("web/util.js"), "export function run() {}\n")
        .expect("write JavaScript module");
}

#[tokio::test]
async fn open_root_renders_graph_and_tree_map_snapshots() {
    let workspace = tempfile::tempdir().expect("create mixed-language fixture");
    fixture(workspace.path());
    let storage = tempfile::tempdir().expect("create isolated application storage");
    let directories = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );

    let opened = open_workspace(Some(workspace.path().to_path_buf()), directories)
        .await
        .expect("open real workspace")
        .expect("explicit root opens a coordinator");
    let snapshot = opened
        .coordinator
        .wait_for_idle()
        .await
        .expect("workspace reaches a terminal snapshot");
    assert!(matches!(
        snapshot.status(),
        WorkspaceStatus::Ready { .. } | WorkspaceStatus::Partial { .. }
    ));
    assert_eq!(snapshot.source().len(), 4);
    assert_eq!(snapshot.graph().files().len(), 4);
    assert!(
        snapshot
            .graph()
            .files()
            .keys()
            .any(|file| file.path().as_str() == "src/main.rs")
    );
    assert!(
        snapshot
            .graph()
            .files()
            .values()
            .any(|file| !file.edges().is_empty())
    );

    let prepared = prepare_snapshot(&snapshot).expect("prepare app render model");
    let viewport = Viewport::new(1024.0, 768.0);
    let mut scene = CanvasScene::new(prepared.graph, prepared.sources, viewport)
        .expect("create production graph scene");
    let mut state = CanvasState::default();
    for folder in ["src", "web"] {
        state.expansion_mut().expand(codeview_graph::FolderId::new(
            snapshot.root().id(),
            folder.parse().expect("valid fixture folder"),
        ));
    }
    scene
        .refresh(&state, viewport)
        .expect("expand production graph folders");
    fit_scene(&mut scene, &mut state, viewport);
    let graph = scene.snapshot();
    assert!(graph.nodes().iter().any(|node| matches!(
        node.id(),
        NodeId::File(file) if file.path().as_str() == "src/main.rs"
    )));
    assert_ne!(graph.edges(), []);

    scene.set_mode(CanvasMode::TreeMap);
    scene
        .refresh(&state, viewport)
        .expect("prepare production tree-map scene");
    fit_scene(&mut scene, &mut state, viewport);
    let tree = scene.snapshot();
    assert!(!tree.nodes().is_empty());
    assert!(tree.nodes().iter().any(|node| node.label() == "util.js"));

    drop(scene);
    drop(snapshot);
    let coordinator = Arc::try_unwrap(opened.coordinator).expect("test owns the only coordinator");
    coordinator.shutdown().await.expect("shutdown coordinator");
}

#[tokio::test]
async fn search_snippet_borrows_prepared_document_text() -> anyhow::Result<()> {
    use anyhow::Context as _;
    use codeview_search::SearchOutcome;
    use codeview_workspace::WorkspaceCoordinator;

    // Arrange: совпадение занимает часть первой строки UTF-8.
    let root = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    fs::write(root.path().join("example.py"), "# пример\npass\n")?;
    let workspace = WorkspaceCoordinator::open(root.path(), &dirs).await?;
    let snapshot = workspace.wait_for_idle().await?;
    workspace.shutdown().await?;

    // Act: берём строку из индекса той же ревизии.
    let prepared = prepare_snapshot(&snapshot)?;
    let (file, document) = prepared
        .documents
        .first_key_value()
        .context("нет документа")?;
    let SearchOutcome::Matches(hits) = prepared.search.find_in_file("пример", file)? else {
        anyhow::bail!("нет совпадения");
    };
    let hit = hits.first().context("пустой результат поиска")?;
    let snippet = prepared.search.snippet(hit).context("нет строки")?;

    // Assert: поиск не хранит вторую копию текста.
    assert_eq!(snippet, "# пример");
    assert_eq!(snippet.as_ptr(), document.as_ptr());
    Ok(())
}

#[tokio::test]
async fn prepare_snapshot_uses_file_path_for_syntax_profile() {
    let workspace = tempfile::tempdir().expect("create Python fixture");
    fs::write(workspace.path().join("example.py"), "# comment\n").expect("write Python source");
    let storage = tempfile::tempdir().expect("create isolated application storage");
    let directories = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let opened = open_workspace(Some(workspace.path().to_path_buf()), directories)
        .await
        .expect("open real workspace")
        .expect("explicit root opens a coordinator");
    let snapshot = opened
        .coordinator
        .wait_for_idle()
        .await
        .expect("workspace reaches a terminal snapshot");

    let prepared = prepare_snapshot(&snapshot).expect("prepare app render model");

    let source = prepared
        .sources
        .iter()
        .find(|(file, _)| file.path().as_str() == "example.py")
        .map(|(_, source)| source)
        .expect("prepared Python source");
    assert_eq!(
        source
            .lines()
            .first()
            .expect("строка Python")
            .spans()
            .first()
            .expect("токен Python")
            .class_index(),
        3
    );

    drop(snapshot);
    let coordinator = Arc::try_unwrap(opened.coordinator).expect("test owns the only coordinator");
    coordinator.shutdown().await.expect("shutdown coordinator");
}

fn fit_scene(scene: &mut CanvasScene, state: &mut CanvasState, viewport: Viewport) {
    let content = scene.snapshot().content();
    assert!(content.width() > 0.0 && content.height() > 0.0);
    assert!(state.camera_mut().fit_to(content, viewport));
    scene.refresh(state, viewport).expect("fit visible scene");
}
