use std::{fs, path::Path};

use codeview_persistence::AppDirectories;
use gpui_kit::test::TestWindowExt as _;

use super::{Repository, Ui};

const CODE_ONLY: &str = "layout-code-files-only";
const CHANGED_ONLY: &str = "git-only-changed";
const CLEAN_CODE: &str = "clean.rs";
const CLEAN_DOC: &str = "clean.md";
const EDITED_CODE: &str = "edited.rs";
const EDITED_DOC: &str = "edited.md";

#[test]
fn quick_settings_and_git_combine_independent_filters() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let root = project.path();
    for path in [CLEAN_CODE, EDITED_CODE] {
        fs::write(root.join(path), "fn old() {}\n")?;
    }
    for path in [CLEAN_DOC, EDITED_DOC] {
        fs::write(root.join(path), "# Before\n")?;
    }
    Repository::run_fixture_command(root, &["init", "-q"]);
    Repository::run_fixture_command(root, &["add", "--all"]);
    Repository::run_fixture_command(root, &["commit", "-qm", "base"]);
    fs::write(root.join(EDITED_CODE), "fn new() {}\n")?;
    fs::write(root.join(EDITED_DOC), "# After\n")?;

    let mut ui = Ui::start(directories(storage.path()), Some(root));
    let all = [CLEAN_DOC, CLEAN_CODE, EDITED_DOC, EDITED_CODE];
    wait_for_files(&mut ui, &all);

    for (action, expected) in [
        (CODE_ONLY, [CLEAN_CODE, EDITED_CODE].as_slice()),
        (CHANGED_ONLY, [EDITED_CODE].as_slice()),
        (CHANGED_ONLY, [CLEAN_CODE, EDITED_CODE].as_slice()),
        (CHANGED_ONLY, [EDITED_CODE].as_slice()),
        (CODE_ONLY, [EDITED_DOC, EDITED_CODE].as_slice()),
        (CHANGED_ONLY, all.as_slice()),
    ] {
        toggle_filter(&mut ui, action);
        wait_for_files(&mut ui, expected);
    }
    Ok(())
}

#[test]
fn quick_settings_work_without_git_and_restore_code_only() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let root = project.path();
    let dirs = directories(storage.path());
    fs::write(root.join(CLEAN_CODE), "fn main() {}\n")?;
    fs::write(root.join(CLEAN_DOC), "# Project\n")?;

    let mut ui = Ui::start(dirs.clone(), Some(root));
    wait_for_files(&mut ui, &[CLEAN_DOC, CLEAN_CODE]);
    toggle_filter(&mut ui, CODE_ONLY);
    wait_for_files(&mut ui, &[CLEAN_CODE]);
    drop(ui);

    let mut reopened = Ui::start(dirs, Some(root));
    wait_for_files(&mut reopened, &[CLEAN_CODE]);
    reopened.click("canvas-quick-settings");
    reopened.frame(|_, window, _| {
        assert_eq!(window.find(CODE_ONLY).checked(), Some(true));
        assert!(window.try_find(CHANGED_ONLY).is_none());
        assert!(window.try_find("canvas-git").is_none());
        assert!(window.try_find("git-diff").is_none());
    });
    Ok(())
}

fn directories(storage: &Path) -> AppDirectories {
    AppDirectories::from_roots(&storage.join("support"), &storage.join("cache"))
}

fn toggle_filter(ui: &mut Ui, id: &str) {
    ui.click(if id == CODE_ONLY {
        "canvas-quick-settings"
    } else {
        "canvas-git"
    });
    ui.click(id);
    ui.press(&["escape"]);
}

fn wait_for_files(ui: &mut Ui, expected: &[&str]) {
    ui.wait_for(|view, cx| {
        let canvas = view.canvas.read(cx);
        view.documents
            .keys()
            .filter(|file| canvas.code_card(file).is_some())
            .map(|file| file.path().as_str())
            .eq(expected.iter().copied())
    });
}
