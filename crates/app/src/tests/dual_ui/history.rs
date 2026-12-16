use std::{fs, path::Path, process::Command};

use codeview_persistence::AppDirectories;
use gpui_kit::test::TestWindowExt as _;

use super::Ui;
use crate::app::{git_lines::Repository, git_lines::history::Revision, history::HistoryAction};

fn inspect(root: &Path, args: &[&str]) -> Vec<u8> {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success());
    output.stdout
}

fn request(ui: &mut Ui, action: HistoryAction) {
    ui.cx.update(|cx| {
        ui.view
            .update(cx, |view, cx| view.history_action(action, cx));
    });
    ui.wait_for(|view, _| !view.history.busy);
    ui.frame(|view, _, _| assert_eq!(view.history.error, None));
}

fn search(ui: &mut Ui, picker: &str, query: &str) -> anyhow::Result<()> {
    ui.click("git-diff-base");
    ui.click(picker);
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.click("git-revision-search", cx);
        window.input(query, cx);
    })?;
    ui.wait_for(|view, _| !view.history.busy);
    Ok(())
}

#[test]
fn diff_picker_tracks_live_edits_then_shows_parent_diff_until_escape() -> anyhow::Result<()> {
    // Arrange: HEAD, база ветки и рабочий файл содержат разные версии.
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let root = project.path();
    let file = root.join("lib.rs");
    Repository::run_fixture_command(root, &["init", "-q", "-b", "main"]);
    for version in ["base", "middle", "tip"] {
        fs::write(&file, format!("fn {version}() {{}}\n"))?;
        Repository::run_fixture_command(root, &["add", "--all"]);
        Repository::run_fixture_command(root, &["commit", "-qm", version]);
    }
    Repository::run_fixture_command(
        root,
        &["update-ref", "refs/remotes/origin/release", "HEAD~2"],
    );
    let middle = String::from_utf8(inspect(root, &["rev-parse", "HEAD^"]))?;
    let tip = inspect(root, &["rev-parse", "HEAD"]);
    fs::write(&file, "fn local() {}\n")?;
    let mut ui = Ui::start(dirs, Some(root));
    ui.wait_for(|view, _| view.documents.len() == 1);
    let id = ui.frame(|view, _, _| view.documents.keys().next().unwrap().clone());
    let wait_for_document = |ui: &mut Ui, expected: &str| {
        ui.wait_for(|view, _| {
            view.documents
                .get(&id)
                .is_some_and(|text| text.as_ref() == expected)
        });
    };
    let wait_for_base = |ui: &mut Ui, expected: &str| {
        ui.wait_for(|view, _| {
            view.changes
                .data
                .files
                .get(&id)
                .and_then(|change| change.base.as_deref())
                == Some(expected)
        });
    };
    ui.frame(|view, window, _| {
        assert!(window.try_find("git-compare-revisions").is_none());
        assert!(window.try_find("git-exit-comparison").is_none());
        assert_eq!(
            view.changes.data.files.get(&id).unwrap().base.as_deref(),
            Some("fn tip() {}\n")
        );
    });

    // Act: сравниваем с веткой, меняем файл и открываем прежний коммит.
    ui.click("git-diff");
    ui.click("git-diff-mode-split");
    search(&mut ui, "git-pick-branch", "release")?;
    ui.frame(|_, window, _| {
        assert!(window.try_find("git-branch:refs/heads/main").is_none());
    });
    ui.click("git-branch:refs/remotes/origin/release");
    wait_for_base(&mut ui, "fn base() {}\n");
    fs::write(&file, "fn latest() {}\n")?;
    wait_for_document(&mut ui, "fn latest() {}\n");
    ui.frame(|view, window, cx| {
        assert!(window.try_find("git-compare-revisions").is_none());
        assert!(window.find("git-exit-comparison").visible());
        assert_eq!(
            view.changes.data.files.get(&id).unwrap().base.as_deref(),
            Some("fn base() {}\n")
        );
        assert_eq!(
            view.canvas.read(cx).diff_options().mode,
            codeview_canvas::DiffMode::Split
        );
    });
    ui.click("git-exit-comparison");
    wait_for_base(&mut ui, "fn tip() {}\n");
    search(&mut ui, "git-pick-commit", "MIDDLE")?;
    ui.frame(|_, window, _| {
        let tip = std::str::from_utf8(&tip).unwrap().trim();
        assert!(window.try_find(format!("git-commit:{tip}")).is_none());
    });
    ui.click(&format!("git-commit:{}", middle.trim()));

    // Assert: снимок сравнивается с родителем, а Esc возвращает последние правки.
    wait_for_document(&mut ui, "fn middle() {}\n");
    ui.frame(|view, window, _| {
        assert!(window.try_find("git-compare-revisions").is_none());
        assert!(window.find("git-exit-comparison").visible());
        assert_eq!(
            view.changes.data.files.get(&id).unwrap().base.as_deref(),
            Some("fn base() {}\n")
        );
    });
    ui.press(&["escape"]);
    wait_for_document(&mut ui, "fn latest() {}\n");
    assert_eq!(inspect(root, &["rev-parse", "HEAD"]), tip);
    assert_eq!(fs::read_to_string(&file)?, "fn latest() {}\n");
    Ok(())
}

#[test]
fn history_snapshot_swap_and_exit_do_not_checkout_or_lose_live_edits() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let root = project.path();
    let file = root.join("lib.rs");
    Repository::run_fixture_command(root, &["init", "-q", "-b", "main"]);
    for version in ["old", "new"] {
        fs::write(&file, format!("fn {version}() {{}}\n"))?;
        Repository::run_fixture_command(root, &["add", "--all"]);
        Repository::run_fixture_command(root, &["commit", "-qm", version]);
    }
    let status = ["status", "--porcelain", "-z"];
    let head = ["rev-parse", "HEAD"];
    fs::write(&file, "fn local() {}\n")?;
    let before = inspect(root, &status);
    let tip = inspect(root, &head);
    let mut ui = Ui::start(dirs, Some(root));
    ui.wait_for(|view, _| view.documents.len() == 1);
    let id = ui.frame(|view, _, _| view.documents.keys().next().unwrap().clone());
    ui.cx.update(|cx| {
        ui.view.update(cx, crate::CodeView::show_history);
    });
    ui.wait_for(|view, _| !view.history.busy);
    let old = ui.frame(|view, _, _| {
        assert_eq!(view.history.commits.len(), 2);
        view.history.commits.last().unwrap().oid.clone()
    });
    ui.click(&format!("history-commit:{old}"));
    ui.click("history-snapshot");
    ui.wait_for(|view, _| !view.history.busy);
    ui.frame(|view, _, _| assert_eq!(view.documents.get(&id).unwrap().as_ref(), "fn old() {}\n"));
    let base = Revision::Commit(old);
    request(
        &mut ui,
        HistoryAction::Compare(base.clone(), Revision::Working),
    );
    ui.frame(|view, _, _| {
        let change = view.changes.data.files.get(&id).unwrap();
        assert_eq!(change.current.as_deref(), Some("fn local() {}\n"));
    });
    ui.click("git-compare-revisions");
    ui.click("history-compare-swap");
    ui.click("history-compare-submit");
    ui.wait_for(|view, _| !view.history.busy);
    ui.frame(|view, _, _| {
        assert_eq!(view.history.comparison, Some((Revision::Working, base)));
        let change = view.changes.data.files.get(&id).unwrap();
        assert_eq!(change.base.as_deref(), Some("fn local() {}\n"));
        assert_eq!(change.current.as_deref(), Some("fn old() {}\n"));
    });
    assert_eq!(inspect(root, &status), before);
    assert_eq!(fs::read_to_string(&file)?, "fn local() {}\n");
    fs::write(&file, "fn latest() {}\n")?;
    ui.wait_for(|view, _| {
        view.coordinator
            .as_ref()
            .unwrap()
            .snapshot()
            .source()
            .get_file(&id)
            .is_some_and(|source| source.content().as_ref() == b"fn latest() {}\n")
    });
    ui.frame(|view, _, _| assert_eq!(view.documents.get(&id).unwrap().as_ref(), "fn old() {}\n"));
    ui.click("git-exit-comparison");
    ui.wait_for(|view, _| {
        view.documents
            .get(&id)
            .is_some_and(|text| text.as_ref() == "fn latest() {}\n")
    });
    assert_eq!(inspect(root, &status), before);
    assert_eq!(inspect(root, &head), tip);
    assert_eq!(inspect(root, &["branch", "--show-current"]), b"main\n");
    Ok(())
}
