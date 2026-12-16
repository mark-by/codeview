use std::fs;

use codeview_canvas::CanvasDelta;
use codeview_persistence::AppDirectories;

use super::Ui;
use crate::app::saved_views::ViewAction;

#[test]
fn opening_a_copy_restores_selection_and_visibility_without_reverting_the_updated_view()
-> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let project = storage.path().join("project");
    fs::create_dir_all(project.join("src"))?;
    fs::write(project.join("src/lib.rs"), "fn run() {}")?;
    fs::write(project.join("main.rs"), "fn main() {}")?;
    let mut ui = Ui::start(dirs, Some(&project));
    ui.wait_for(|view, _| view.documents.len() == 2);
    let (file, original, copy) = ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let file = view
                .documents
                .keys()
                .find(|f| f.path().as_str() == "src/lib.rs")
                .unwrap()
                .clone();
            view.canvas.update(cx, |canvas, cx| {
                canvas.update_selection(|s| s.replace_file(file.clone()), cx);
            });
            view.view_action(ViewAction::Save("All".into()), cx)
                .unwrap();
            let id = view.active_view.unwrap();
            view.view_action(ViewAction::Duplicate(id), cx).unwrap();
            let copy = view
                .settings
                .as_ref()
                .unwrap()
                .saved_views()
                .iter()
                .find(|other| other.id() != id)
                .unwrap()
                .id();
            view.view_action(ViewAction::Rename(copy, "Library".into()), cx)
                .unwrap();
            view.hide_root_tree_path((file.root(), "src"), cx);
            (file, id, copy)
        })
    });
    ui.wait_for(|view, cx| view.canvas.read(cx).code_card(&file).is_none());
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.view_action(ViewAction::Update(original), cx).unwrap();
            view.view_action(ViewAction::Open(copy), cx).unwrap();
        });
    });
    ui.wait_for(|view, cx| view.canvas.read(cx).code_card(&file).is_some());
    ui.frame(|view, _, cx| {
        let selection = view.canvas.read(cx).state().selection();
        assert!(selection.selected_files().eq([&file]));
        assert!(!view.files.is_root_path_hidden(file.root(), "src"));
    });
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.view_action(ViewAction::Open(original), cx).unwrap();
            view.view_action(ViewAction::Remove(copy), cx).unwrap();
        });
    });
    ui.wait_for(|view, cx| view.canvas.read(cx).code_card(&file).is_none());
    ui.frame(|view, _, _| {
        assert!(view.files.is_root_path_hidden(file.root(), "src"));
        assert_eq!(view.settings.as_ref().unwrap().saved_views().len(), 1);
        assert_eq!(view.active_view, Some(original));
    });
    Ok(())
}

#[test]
fn named_view_survives_pan_restart_and_missing_selection() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let project = storage.path().join("project");
    fs::create_dir_all(project.join("src"))?;
    let old = project.join("src/old.rs");
    fs::write(&old, "fn old() {}")?;
    fs::write(project.join("src/live.rs"), "fn live() {}")?;
    let mut ui = Ui::start(dirs.clone(), Some(&project));
    ui.wait_for(|view, _| view.documents.len() == 2);
    let (id, camera) = ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let file = view
                .documents
                .keys()
                .find(|f| f.path().as_str() == "src/old.rs")
                .unwrap();
            view.canvas.update(cx, |canvas, cx| {
                canvas.update_selection(|selection| selection.replace_file(file.clone()), cx);
                canvas.set_dependencies_visible(false, cx);
                canvas
                    .state_mut()
                    .camera_mut()
                    .pan_by(CanvasDelta::new(37., 13.));
            });
            let camera = *view.canvas.read(cx).state().camera();
            view.view_action(ViewAction::Save("Before".into()), cx)
                .unwrap();
            let id = view.active_view.unwrap();
            view.canvas.update(cx, |canvas, cx| {
                canvas.set_dependencies_visible(true, cx);
                canvas
                    .state_mut()
                    .camera_mut()
                    .pan_by(CanvasDelta::new(101., 49.));
            });
            view.view_state_changed(cx);
            (id, camera)
        })
    });
    drop(ui);
    fs::rename(old, project.join("src/new.rs"))?;
    let mut reopened = Ui::start(dirs, None);
    reopened.wait_for(|view, _| {
        view.documents
            .keys()
            .any(|f| f.path().as_str() == "src/new.rs")
    });
    reopened.cx.update(|cx| {
        reopened.view.update(cx, |view, cx| {
            assert_ne!(view.canvas.read(cx).state().camera(), &camera);
            view.view_action(ViewAction::Open(id), cx).unwrap();
        });
    });
    reopened.cx.run_until_parked();
    reopened.frame(|view, _, cx| {
        let state = view.canvas.read(cx).state();
        assert_eq!(state.camera(), &camera);
        assert!(!state.filters().display().dependencies_visible());
        assert!(!state.selection().has_selection());
        assert_eq!(view.documents.len(), 2);
    });
    Ok(())
}
