use std::fs;

use codeview_persistence::AppDirectories;
use gpui_kit::test::TestWindowExt as _;

use super::Ui;

#[test]
fn applying_exclusions_to_one_root_keeps_the_other_root_and_its_index() -> anyhow::Result<()> {
    const PATTERNS: [&str; 3] = ["generated/**", "*_gen.go", "/mock/"];
    const EXCLUDED: [&str; 3] = ["generated/data.rs", "src/types_gen.go", "mock/deep/data.go"];
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let first = storage.path().join("first");
    let second = storage.path().join("second");
    for root in [&first, &second] {
        fs::create_dir_all(root.join("generated"))?;
        fs::create_dir_all(root.join("src"))?;
        fs::create_dir_all(root.join("mock/deep"))?;
        let [rust, go, mock] = EXCLUDED;
        fs::write(root.join(rust), "fn generated() {}")?;
        fs::write(root.join(go), "package example\n")?;
        fs::write(root.join(mock), "package example\n")?;
        fs::write(root.join("main.rs"), "fn main() {}")?;
    }
    let mut ui = Ui::start(dirs.clone(), Some(&first));
    ui.wait_for(|view, _| view.documents.len() == 4);
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| view.add_folder(second, cx));
    });
    ui.wait_for(|view, _| view.documents.len() == 8);
    let (first_id, second_id) = ui.frame(|view, _, _| {
        let [first, second] = view.settings.as_ref().unwrap().roots() else {
            panic!("ожидаются два корня")
        };
        (first.id(), second.id())
    });
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let mut draft = crate::app::indexing::Rules::from_settings(
                view.settings.as_ref().unwrap(),
                first_id,
            );
            draft.patterns.push("generated/**".into());
            view.apply_indexing((first_id, draft), cx)
                .expect("запустить анализ первой папки");
            view.cancel_root(first_id, cx);
        });
    });
    ui.wait_for(|view, _| {
        view.snapshot_for(first_id).is_some_and(|snapshot| {
            matches!(
                snapshot.status(),
                codeview_workspace::WorkspaceStatus::Cancelled { .. }
            )
        })
    });
    ui.frame(|view, _, _| {
        assert_eq!(
            view.settings.as_ref().unwrap().excluded_patterns(first_id),
            [] as [&str; 0]
        );
        assert_eq!(view.documents.len(), 8);
    });
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let mut rules = crate::app::indexing::Rules::from_settings(
                view.settings.as_ref().unwrap(),
                second_id,
            );
            rules.patterns.extend(PATTERNS.map(str::to_owned));
            view.apply_indexing((second_id, rules), cx)
                .expect("применить маску");
        });
    });
    let matches = |view: &crate::CodeView, _: &gpui_kit::App| {
        view.documents.len() == 5
            && EXCLUDED.iter().all(|&path| {
                view.documents
                    .keys()
                    .any(|id| id.root() == first_id && id.path().as_str() == path)
                    && !view
                        .documents
                        .keys()
                        .any(|id| id.root() == second_id && id.path().as_str() == path)
            })
    };
    ui.wait_for(matches);
    drop(ui);
    let mut restored = Ui::start(dirs, None);
    restored.wait_for(matches);
    restored.frame(|view, _, _| {
        let settings = view.settings.as_ref().unwrap();
        assert_eq!(settings.excluded_patterns(first_id), [] as [&str; 0]);
        assert_eq!(settings.excluded_patterns(second_id), PATTERNS);
    });
    Ok(())
}

#[test]
fn root_code_switch_keeps_documents_and_other_cards_available() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let project = tempfile::tempdir()?;
    fs::write(project.path().join("lib.rs"), "mod util;\n")?;
    fs::write(project.path().join("util.rs"), "pub fn run() {}\n")?;
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, cx| {
        view.canvas
            .read(cx)
            .snapshot()
            .is_some_and(|s| !s.edges().is_empty())
    });
    let (root, bounds) = ui.frame(|view, _, cx| {
        let frame = view.canvas.read(cx).snapshot().unwrap();
        (view.settings.as_ref().unwrap().root().id(), frame.content())
    });
    for action in [
        crate::app::roots::RootAction::Code,
        crate::app::roots::RootAction::Dependencies,
    ] {
        ui.cx.update(|cx| {
            ui.view
                .update(cx, |view, cx| view.root_action((root, action), cx));
        });
    }
    ui.wait_for(|view, cx| {
        view.canvas.read(cx).snapshot().is_some_and(|s| {
            !s.nodes().is_empty()
                && s.nodes().iter().all(|node| node.source().is_none())
                && s.edges().is_empty()
        })
    });
    ui.frame(|view, _, cx| {
        assert_eq!(view.documents.len(), 2);
        assert_eq!(view.canvas.read(cx).snapshot().unwrap().content(), bounds);
    });
    Ok(())
}

#[test]
fn two_roots_keep_distinct_files_through_restart_and_removal() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let first = storage.path().join("first");
    let second = storage.path().join("second");
    for (root, source) in [(&first, "fn one() {}"), (&second, "fn two() {}")] {
        fs::create_dir_all(root.join("src"))?;
        fs::write(root.join("src/lib.rs"), source)?;
    }
    let mut ui = Ui::start(dirs.clone(), Some(&first));
    ui.wait_for(|view, _| view.documents.len() == 1);
    ui.cx.update(|cx| {
        ui.view
            .update(cx, |view, cx| view.add_folder(second.clone(), cx));
    });
    ui.wait_for(|view, _| view.documents.len() == 2);
    let first_id = check_distinct_documents(&mut ui);
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.hide_root_tree_path((first_id, "src/lib.rs"), cx);
        });
    });
    let only_second_visible = |view: &crate::CodeView, cx: &gpui_kit::App| {
        let canvas = view.canvas.read(cx);
        view.documents.len() == 2
            && view
                .documents
                .keys()
                .all(|id| canvas.code_card(id).is_some() == (id.root() != first_id))
    };
    ui.wait_for(only_second_visible);
    let workspace = storage.path().join("two.codeview");
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.save_workspace_file(workspace.clone(), cx);
        });
    });
    ui.wait_for(|view, _| {
        view.recent_projects
            .iter()
            .any(|entry| entry.path == workspace)
    });
    drop(ui);

    let mut restored = Ui::start(dirs, None);
    restored.wait_for(only_second_visible);
    let other = restored.frame(|view, _, _| {
        view.documents
            .keys()
            .find(|file| file.root() != first_id)
            .unwrap()
            .clone()
    });
    restored
        .cx
        .update_window(restored.window, |_, window, cx| {
            restored
                .view
                .update(cx, |view, cx| view.open_file_outline((&other, window), cx));
        })?;
    restored.frame(|view, window, cx| {
        let frame = view.canvas.read(cx).snapshot().unwrap();
        assert!(
            window
                .find("file-outline-symbol:second/src/lib.rs:3")
                .visible()
        );
        assert!(
            frame
                .nodes()
                .iter()
                .any(|node| node.label() == "second/lib.rs")
        );
    });
    restored.cx.update(|cx| {
        restored.view.update(cx, |view, cx| {
            view.root_action((first_id, crate::app::roots::RootAction::Remove), cx);
        });
    });
    restored.wait_for(|view, _| view.documents.len() == 1);
    restored.frame(|view, _, _| {
        assert!(
            view.documents
                .iter()
                .all(|(id, text)| id.root() != first_id && &**text == "fn two() {}")
        );
    });
    assert_eq!(fs::read_to_string(first.join("src/lib.rs"))?, "fn one() {}");
    restored.cx.update(|cx| {
        restored
            .view
            .update(cx, |view, cx| view.open_workspace_file(workspace, cx));
    });
    restored.wait_for(only_second_visible);
    Ok(())
}

fn check_distinct_documents(ui: &mut Ui) -> codeview_model::RootId {
    ui.frame(|view, _, _| {
        let files = &view.documents;
        assert!(files.keys().all(|id| id.path().as_str() == "src/lib.rs"));
        let first = view.settings.as_ref().unwrap().root().id();
        assert!(
            files
                .iter()
                .any(|(id, text)| id.root() == first && &**text == "fn one() {}")
        );
        assert!(
            files
                .iter()
                .any(|(id, text)| id.root() != first && &**text == "fn two() {}")
        );
        first
    })
}
