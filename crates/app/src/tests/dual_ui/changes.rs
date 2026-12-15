use std::{fs, path::Path, process::Command};

use codeview_persistence::AppDirectories;
use gpui_kit::test::TestWindowExt as _;

use super::Ui;
use crate::{changes::ChangeAction, tests::git_lines::git};

fn status(project: &Path) -> Vec<u8> {
    let result = Command::new("git")
        .args(["--no-optional-locks", "status", "--porcelain", "-z"])
        .current_dir(project)
        .output()
        .unwrap();
    assert!(result.status.success());
    result.stdout
}

#[test]
fn local_folder_without_git_opens_without_a_comparison_bar() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    fs::write(project.path().join("main.rs"), "fn main() {}\n")?;
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, _| view.documents.len() == 1);
    ui.frame(|view, window, cx| {
        assert!(window.try_find("git-diff").is_none());
        assert!(view.changes.data.errors.is_empty());
        assert!(!view.canvas.read(cx).diff_visible());
    });
    Ok(())
}

#[test]
fn diff_and_changed_only_are_independent_and_leave_the_worktree_intact() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let root = project.path();
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    fs::write(root.join("clean.rs"), "fn clean() {}\n")?;
    fs::write(root.join("edit.rs"), "fn old() {}\n\nfn untouched() {}\n")?;
    fs::write(root.join("gone.rs"), "fn gone() {}\n")?;
    git(root, &["init", "-q"]);
    git(root, &["add", "--all"]);
    git(root, &["commit", "-qm", "base"]);
    fs::write(
        root.join("edit.rs"),
        "fn new() {}\n\nfn untouched() {}\nfn extra() {}\n",
    )?;
    fs::write(root.join("added.rs"), "fn added() {}\n")?;
    fs::remove_file(root.join("gone.rs"))?;
    let before = status(root);
    let mut ui = Ui::start(dirs, Some(root));
    ui.wait_for(|view, _| view.documents.len() == 3);
    let (clean, edited) = ui.frame(|view, window, cx| {
        assert!(window.find("git-diff").visible());
        assert!(!view.canvas.read(cx).diff_visible());
        assert_eq!(view.changes.data.files.len(), 3);
        assert_eq!(view.changes.blocks.len(), 4);
        let file = |path| {
            view.documents
                .keys()
                .find(|f| f.path().as_str() == path)
                .unwrap()
                .clone()
        };
        (file("clean.rs"), file("edit.rs"))
    });
    for (enabled, only_changed) in [(true, false), (true, true), (false, true), (false, false)] {
        ui.cx.update(|cx| {
            ui.view.update(cx, |view, cx| {
                view.change_action(ChangeAction::OnlyChanged(only_changed), cx);
            });
        });
        if ui.frame(|view, _, cx| view.canvas.read(cx).diff_visible() != enabled) {
            ui.click("git-diff");
        }
        ui.wait_for(|view, cx| view.canvas.read(cx).code_card(&clean).is_none() == only_changed);
        ui.frame(|view, _, cx| {
            let canvas = view.canvas.read(cx);
            assert_eq!(canvas.diff_visible(), enabled);
            assert!(canvas.code_card(&edited).is_some());
            assert_eq!(view.documents.len(), 3);
        });
    }
    ui.click("git-diff");
    ui.click("git-diff-next");
    ui.frame(|view, _, cx| {
        let canvas = view.canvas.read(cx);
        assert!(canvas.has_navigation_highlight());
        assert!(canvas.state().selection().selected_files().eq([&edited]));
    });
    ui.click("git-diff-next");
    ui.click("git-diff-next");
    ui.frame(|view, window, _| {
        assert_eq!(view.navigation, crate::shell::NavigationSection::Changes);
        let root = *edited.root().as_uuid();
        assert!(window.find(format!("git-change:{root}:gone.rs")).visible());
    });
    ui.click("git-diff-next");
    ui.frame(|view, _, cx| {
        let selection = view.canvas.read(cx).state().selection();
        assert_eq!(
            selection.selected_files().next().unwrap().path().as_str(),
            "added.rs"
        );
    });
    assert_eq!(status(root), before);
    Ok(())
}
