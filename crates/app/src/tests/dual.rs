use super::*;
use codeview_canvas::CanvasContent;
use codeview_search::{PathId, SearchOutcome};

#[tokio::test]
async fn nested_path_stays_on_map_and_only_indexes_text_when_enabled() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let store = tempfile::tempdir()?;
    let dirs =
        AppDirectories::from_roots(&store.path().join("support"), &store.path().join("cache"));
    let folder = project.path().join("omitted/deep");
    fs::create_dir_all(&folder)?;
    fs::write(project.path().join(".gitignore"), "omitted/\n")?;
    fs::write(folder.join("notes.md"), "unique content marker")?;
    let coordinator = codeview_workspace::WorkspaceCoordinator::open(project.path(), &dirs).await?;
    for (first, skip) in [(true, true), (false, false), (false, true)] {
        if !first {
            coordinator.set_skip_gitignore(skip)?;
        }
        let snapshot = coordinator.wait_for_idle().await?;
        let prepared = prepare_snapshot(&snapshot)?;
        let id =
            codeview_model::FileId::new(snapshot.root().id(), "omitted/deep/notes.md".parse()?);
        let hit = PathId::File(id.clone());
        assert_eq!(
            prepared.search.find_paths("omitted/deep/notes.md"),
            SearchOutcome::Matches(vec![hit.clone()])
        );
        assert_eq!(prepared.search.tree_only(&hit), skip);
        assert_eq!(prepared.documents.contains_key(&id), !skip);
        assert_eq!(prepared.sources.contains_key(&id), !skip);
        assert_eq!(
            matches!(
                prepared
                    .search
                    .find_in_code("unique content marker", &[id.clone()].into()),
                SearchOutcome::Matches(_)
            ),
            !skip
        );
        let vp = Viewport::new(1200., 800.);
        let mut scene = CanvasScene::from_content(
            CanvasContent::new(prepared.graph, prepared.sources, prepared.dirty_folders)
                .with_inventory(prepared.inventory),
            vp,
        )?;
        let mut state = CanvasState::default();
        for dir in ["omitted", "omitted/deep"] {
            state
                .expansion_mut()
                .expand(codeview_graph::FolderId::new(id.root(), dir.parse()?));
        }
        for mode in [CanvasMode::TreeMap, CanvasMode::Graph] {
            scene.set_mode(mode);
            scene.refresh(&state, vp)?;
            fit_scene(&mut scene, &mut state, vp);
            assert_eq!(
                scene
                    .snapshot()
                    .nodes()
                    .iter()
                    .any(|n| n.id() == &NodeId::File(id.clone())),
                mode == CanvasMode::TreeMap || !skip
            );
        }
    }
    coordinator.shutdown().await?;
    Ok(())
}
