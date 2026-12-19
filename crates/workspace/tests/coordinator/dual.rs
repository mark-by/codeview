use super::*;
use codeview_graph::NodeId;

#[tokio::test]
async fn ignored_text_has_tree_geometry_but_no_document_or_resolved_edge() -> Result<(), TestError>
{
    let fixture = Fixture::new()?;
    fixture.write(".gitignore", b"generated/\n")?;
    fixture.write("scope/.gitignore", b"*.txt\n!keep.txt\n")?;
    fixture.write("scope/.ignore", b"private/\n")?;
    fixture.write("scope/keep.txt", b"keep")?;
    fixture.write("scope/drop.txt", b"skip")?;
    fixture.write("scope/private/a.txt", b"never")?;
    fixture.write("other/private/a.txt", b"visible")?;
    fixture.write(".git/info/exclude", b"AGENTS.md\n")?;
    fixture.write("AGENTS.md", b"visible")?;
    fixture.write(".assets/nul.db", b"binary\0data")?;
    #[cfg(unix)]
    std::os::unix::fs::symlink("generated", fixture.root.join("alias")).test_expect("symlink")?;
    fixture.write("main.js", b"import './generated/nested/value.js';\n")?;
    fixture.write("generated/nested/value.js", b"export const value = 1;\n")?;
    let coordinator = fixture.open().await?;
    let snapshot = settled(&coordinator).await?;
    let id = Fixture::file(&snapshot, "generated/nested/value.js")?;
    assert!(snapshot.source().get(id.path()).is_none());
    assert_eq!(
        dependency_target(&snapshot, "main.js")?,
        DependencyTarget::Unresolved
    );
    assert!(
        snapshot
            .tree_map()
            .rect(&NodeId::File(id.clone()))
            .is_some()
    );
    for skip in [false, true] {
        coordinator.set_skip_gitignore(skip).test_expect("toggle")?;
        let changed = settled(&coordinator).await?;
        assert!(matches!(changed.status(), WorkspaceStatus::Ready { .. }));
        assert_eq!(changed.inventory(), snapshot.inventory());
        assert_eq!(changed.tree_map().rects(), snapshot.tree_map().rects());
        assert_eq!(
            dependency_target(&changed, "main.js")?,
            if skip {
                DependencyTarget::Unresolved
            } else {
                DependencyTarget::Resolved(id.clone())
            }
        );
        for (path, member) in [
            ("generated/nested/value.js", !skip),
            ("scope/drop.txt", !skip),
            ("scope/keep.txt", true),
            ("other/private/a.txt", true),
            ("AGENTS.md", true),
            (".assets/nul.db", false),
        ] {
            let file = Fixture::file(&changed, path)?;
            assert!(changed.inventory().contains_key(&file));
            assert_eq!(
                changed.graph().files().contains_key(&file),
                member,
                "{path}"
            );
        }
        for path in [
            "scope/private/a.txt",
            "alias/nested/value.js",
            ".git/info/exclude",
        ] {
            let file = Fixture::file(&changed, path)?;
            assert!(!changed.inventory().contains_key(&file));
            assert!(!changed.graph().files().contains_key(&file));
        }
    }

    // Нет source delta: только watcher меняет вложенный путь в дереве.
    let watched_id = Fixture::file(&snapshot, "generated/nested/watched.txt")?;
    let mut receiver = coordinator.subscribe();
    fixture.write("generated/nested/watched.txt", b"watch")?;
    for present in [true, false] {
        if !present {
            fs::remove_file(watched_id.path().resolve(&fixture.root)).test_expect("remove")?;
        }
        tokio::time::timeout(
            Duration::from_secs(10),
            receiver.wait_for(|s| {
                s.status().is_terminal() && s.inventory().contains_key(&watched_id) == present
            }),
        )
        .await
        .test_expect("metadata watcher timeout")?
        .test_expect("watch")?;
        let current = coordinator.snapshot();
        assert!(current.source().get(watched_id.path()).is_none());
        let node = NodeId::File(watched_id.clone());
        assert_eq!(current.tree_map().rect(&node).is_some(), present);
        assert!(snapshot.tree_map().rect(&node).is_none());
    }
    coordinator.shutdown().await.test_expect("shutdown")
}
