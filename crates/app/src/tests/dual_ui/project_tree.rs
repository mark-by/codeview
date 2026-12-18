use std::{fs, path::Path};

use codeview_canvas::CanvasStatus;
use codeview_persistence::AppDirectories;
use gpui_kit::test::TestWindowExt as _;

use super::Ui;

fn project_pair() -> anyhow::Result<(tempfile::TempDir, Ui)> {
    let storage = tempfile::tempdir()?;
    let first = storage.path().join("first");
    let second = storage.path().join("second");
    fs::create_dir_all(first.join("src"))?;
    fs::write(first.join("src/lib.rs"), "pub fn first() {}")?;
    fs::write(first.join("main.rs"), "fn main() {}")?;
    fs::create_dir(&second)?;
    fs::write(second.join("second.rs"), "fn second() {}")?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(&first));
    wait_for_files(&mut ui, 2);
    Ok((storage, ui))
}

fn wait_for_files(ui: &mut Ui, count: usize) {
    ui.wait_for(|view, cx| {
        view.documents.len() == count && view.canvas.read(cx).status() == CanvasStatus::Ready
    });
}

fn switch_to(ui: &mut Ui, folder: &Path, count: usize) {
    ui.cx.update(|cx| {
        ui.view
            .update(cx, |view, cx| view.open_root(Some(folder.to_owned()), cx));
    });
    wait_for_files(ui, count);
}

fn hide_library(ui: &mut Ui) {
    ui.click("tree-fold:src");
    ui.click("tree-check:src/lib.rs");
}

fn assert_hidden_library(ui: &mut Ui) {
    ui.frame(|view, window, cx| {
        assert_eq!(window.find("tree-check:src/lib.rs").checked(), Some(false));
        for id in view.documents.keys() {
            assert_eq!(
                view.canvas.read(cx).code_card(id).is_some(),
                id.path().as_str() != "src/lib.rs"
            );
        }
    });
}

#[test]
fn returning_to_folder_restores_disclosure_and_canvas_visibility() -> anyhow::Result<()> {
    let (storage, mut ui) = project_pair()?;
    hide_library(&mut ui);
    switch_to(&mut ui, &storage.path().join("second"), 1);
    switch_to(&mut ui, &storage.path().join("first"), 2);
    assert_hidden_library(&mut ui);
    Ok(())
}

#[test]
fn adding_existing_project_restores_its_tree_under_a_new_root_id() -> anyhow::Result<()> {
    let (storage, mut ui) = project_pair()?;
    hide_library(&mut ui);
    switch_to(&mut ui, &storage.path().join("second"), 1);
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.add_folder(storage.path().join("first"), cx);
        });
    });
    wait_for_files(&mut ui, 3);
    ui.frame(|view, _, cx| {
        let file = view
            .documents
            .keys()
            .find(|id| id.path().as_str() == "src/lib.rs")
            .unwrap();
        assert!(view.canvas.read(cx).code_card(file).is_none());
        assert!(view.files.is_root_path_hidden(file.root(), "src/lib.rs"));
    });
    Ok(())
}

#[test]
fn opening_older_workspace_file_keeps_latest_local_tree() -> anyhow::Result<()> {
    let (storage, mut ui) = project_pair()?;
    let workspace = storage.path().join("before.codeview");
    ui.frame(|view, _, _| view.settings.as_ref().unwrap().save_file(&workspace))?;
    hide_library(&mut ui);
    switch_to(&mut ui, &storage.path().join("second"), 1);
    ui.cx.update(|cx| {
        ui.view
            .update(cx, |view, cx| view.open_workspace_file(workspace, cx));
    });
    wait_for_files(&mut ui, 2);
    assert_hidden_library(&mut ui);
    Ok(())
}
