use std::{fs, path::Path, process::Command};

use codeview_persistence::AppDirectories;
use gpui_kit::test::TestWindowExt as _;

use super::Ui;
use crate::app::{changes::ChangeAction, git_lines::Repository};

mod file_filter;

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
fn expanding_a_visible_separator_keeps_the_other_gap_folded() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let root = project.path();
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let file = root.join("edit.rs");
    let original = "0\n1\n2\n3\n4\n5\n6\n7\n8\n9\n";
    fs::write(&file, original)?;
    Repository::run_fixture_command(root, &["init", "-q"]);
    Repository::run_fixture_command(root, &["add", "--all"]);
    Repository::run_fixture_command(root, &["commit", "-qm", "base"]);
    fs::write(file, original.replace('4', "four"))?;
    let mut ui = Ui::start(dirs, Some(root));
    ui.wait_for(|view, _| view.documents.len() == 1);
    let id = ui.frame(|view, _, _| view.documents.keys().next().unwrap().clone());
    ui.click("canvas-git");
    ui.click("git-diff");
    ui.click("git-diff-mode-unified");
    ui.click("git-diff-collapse");
    ui.press(&["escape"]);
    ui.cx.run_until_parked();
    let gap = |start| format!("diff-gap:{}:edit.rs:{start}", id.root().as_uuid());
    ui.frame(|view, window, cx| {
        let options = view.canvas.read(cx).diff_options();
        assert_eq!(options.mode, codeview_canvas::DiffMode::Unified);
        assert!(options.collapse);
        assert!(window.find(gap(0)).visible());
        assert!(window.find(gap(7)).visible());
    });
    ui.click(&gap(0));
    ui.frame(|_, window, _| {
        assert!(window.try_find(gap(0)).is_none());
        assert!(window.find(gap(7)).visible());
    });
    ui.click("canvas-git");
    ui.click("git-diff-highlight");
    ui.frame(|view, _, cx| {
        let options = view.canvas.read(cx).diff_options();
        assert!(!options.highlight);
        assert_eq!(options.mode, codeview_canvas::DiffMode::Changes);
    });
    Ok(())
}

#[test]
fn comparison_preferences_survive_reopening_the_project() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    prepare_worktree(project.path())?;
    let mut ui = Ui::start(dirs.clone(), Some(project.path()));
    ui.wait_for(|view, _| view.documents.len() == 3);
    let (clean, _) = changed_files(&mut ui);
    ui.frame(|_, window, _| {
        assert!(window.try_find("git-diff").is_none());
        assert!(window.try_find("git-diff-next").is_none());
        let hand = window.find("canvas-tool-move").bounds();
        let git = window.find("canvas-git").bounds();
        let quick = window.find("canvas-quick-settings").bounds();
        assert!(hand.right() <= git.left() && git.right() <= quick.left());
    });
    ui.click("canvas-git");
    ui.click("git-diff");
    ui.click("git-diff-mode-split");
    ui.press(&["escape"]);
    ui.frame(|_, window, _| {
        assert!(window.try_find("git-diff").is_none());
        let next = window.find("git-diff-next").bounds();
        let viewport = window.find("workspace-viewport").bounds();
        assert!(viewport.contains(&next.center()));
        assert!(next.left() > window.find("canvas-quick-settings").bounds().right());
        assert!(next.top() > viewport.center().y);
    });
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.change_action(ChangeAction::Collapse(true), cx);
            view.change_action(ChangeAction::Context(5), cx);
            view.change_action(ChangeAction::OnlyChanged(true), cx);
        });
    });
    ui.wait_for(|view, cx| view.canvas.read(cx).code_card(&clean).is_none());
    drop(ui);

    let mut reopened = Ui::start(dirs, Some(project.path()));
    reopened.wait_for(|view, cx| {
        view.documents.len() == 3
            && view.canvas.read(cx).status() == codeview_canvas::CanvasStatus::Ready
    });
    reopened.frame(|view, _, cx| {
        let canvas = view.canvas.read(cx);
        assert!(canvas.diff_visible());
        assert_eq!(canvas.diff_options().mode, codeview_canvas::DiffMode::Split);
        assert!(canvas.diff_options().collapse);
        assert_eq!(canvas.diff_options().context, 5);
        assert!(view.changes.only_changed);
        assert!(canvas.code_card(&clean).is_none());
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
    prepare_worktree(root)?;
    let before = status(root);
    let mut ui = Ui::start(dirs, Some(root));
    ui.wait_for(|view, _| view.documents.len() == 3);
    let (clean, edited) = changed_files(&mut ui);
    for (enabled, only_changed) in [(true, false), (true, true), (false, true), (false, false)] {
        ui.cx.update(|cx| {
            ui.view.update(cx, |view, cx| {
                view.change_action(ChangeAction::OnlyChanged(only_changed), cx);
            });
        });
        if ui.frame(|view, _, cx| view.canvas.read(cx).diff_visible() != enabled) {
            ui.click("canvas-git");
            ui.click("git-diff");
            ui.press(&["escape"]);
        }
        ui.wait_for(|view, cx| view.canvas.read(cx).code_card(&clean).is_none() == only_changed);
        ui.frame(|view, _, cx| {
            let canvas = view.canvas.read(cx);
            assert_eq!(canvas.diff_visible(), enabled);
            assert!(canvas.code_card(&edited).is_some());
            assert_eq!(view.documents.len(), 3);
        });
    }
    ui.click("canvas-git");
    ui.click("git-diff");
    ui.click("tool-close");
    ui.click("git-diff-next");
    ui.frame(|view, _, cx| {
        let canvas = view.canvas.read(cx);
        assert!(canvas.has_navigation_highlight());
        assert!(canvas.state().selection().selected_files().eq([&edited]));
    });
    let width = |view: &crate::CodeView, cx: &gpui_kit::App| {
        let canvas = view.canvas.read(cx);
        let line = canvas
            .code_card(&edited)?
            .at(codeview_model::ByteOffset::new(0))?;
        Some((line.width() / canvas.state().camera().zoom()).round())
    };
    let original = ui.frame(|view, _, cx| width(view, cx).unwrap());
    ui.press(&["d"]);
    ui.wait_for(|view, cx| width(view, cx).is_some_and(|value| value > original));
    let unified = ui.frame(|view, _, cx| {
        assert_eq!(
            view.canvas.read(cx).diff_options().mode,
            codeview_canvas::DiffMode::Unified
        );
        width(view, cx).unwrap()
    });
    ui.press(&["d"]);
    ui.wait_for(|view, cx| width(view, cx).is_some_and(|value| value > unified));
    ui.click("git-diff-next");
    ui.click("git-diff-next");
    ui.frame(|view, _, cx| {
        let canvas = view.canvas.read(cx);
        let selected = canvas.state().selection().selected_files().next().unwrap();
        assert_eq!(selected.path().as_str(), "gone.rs");
        assert!(!view.documents.contains_key(selected));
    });
    ui.click("git-diff-previous");
    ui.click("git-diff-previous");
    ui.press(&["c"]);
    ui.frame(|view, _, cx| {
        let options = view.canvas.read(cx).diff_options();
        assert!(options.collapse);
        assert_eq!(options.mode, codeview_canvas::DiffMode::Split);
    });
    ui.press(&["c", "shift-d", "shift-d"]);
    ui.wait_for(|view, cx| width(view, cx) == Some(original));
    ui.click("git-diff-next");
    ui.click("git-diff-next");
    ui.frame(|view, window, _| {
        assert_eq!(
            view.navigation,
            crate::app::shell::NavigationSection::Changes
        );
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

fn prepare_worktree(root: &Path) -> anyhow::Result<()> {
    fs::write(root.join("clean.rs"), "fn clean() {}\n")?;
    fs::write(root.join("edit.rs"), "fn old() {}\n\nfn untouched() {}\n")?;
    fs::write(root.join("gone.rs"), "fn gone() {}\n")?;
    Repository::run_fixture_command(root, &["init", "-q"]);
    Repository::run_fixture_command(root, &["add", "--all"]);
    Repository::run_fixture_command(root, &["commit", "-qm", "base"]);
    fs::write(
        root.join("edit.rs"),
        "fn new() {}\n\nfn untouched() {}\nfn extra() {}\n",
    )?;
    fs::write(root.join("added.rs"), "fn added() {}\n")?;
    fs::remove_file(root.join("gone.rs"))?;
    Ok(())
}

fn changed_files(ui: &mut Ui) -> (codeview_model::FileId, codeview_model::FileId) {
    ui.frame(|view, window, cx| {
        assert!(window.find("canvas-git").visible());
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
    })
}
