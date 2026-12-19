use std::{fs, sync::Arc};

use codeview_persistence::AppDirectories;
use gpui_kit::MouseButton;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};

use super::Ui;

fn open_lenses() -> anyhow::Result<(tempfile::TempDir, Ui, codeview_model::FileId)> {
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let project = storage.path().join("project");
    fs::create_dir_all(project.join("src"))?;
    fs::write(project.join("src/lib.rs"), "fn run() {}\n")?;
    let mut ui = Ui::start(dirs, Some(&project));
    ui.wait_for(|view, cx| {
        view.snapshot
            .as_ref()
            .is_some_and(|s| s.status().is_terminal())
            && view.documents.len() == 1
            && view.canvas.read(cx).snapshot().is_some()
    });
    ui.click("open-panel-switcher");
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.render_frame(cx);
        let point = window
            .within("popup-menu")
            .find_by_label("Lenses")
            .bounds()
            .center();
        window.pointer_down(point, MouseButton::Left, cx);
        window.pointer_up(point, MouseButton::Left, cx);
    })?;
    ui.cx.run_until_parked();
    let file = ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let file = view.documents.keys().next().unwrap().clone();
            view.canvas.update(cx, |canvas, cx| {
                canvas.update_selection(|s| s.replace_file(file.clone()), cx);
            });
            file
        })
    });
    Ok((storage, ui, file))
}

#[test]
fn lenses_switch_and_clear_without_replacing_geometry_or_selection() -> anyhow::Result<()> {
    let (_storage, mut ui, file) = open_lenses()?;
    let (snapshot, camera) = ui.frame(|view, _, cx| {
        let canvas = view.canvas.read(cx);
        (
            Arc::clone(canvas.snapshot().unwrap()),
            *canvas.state().camera(),
        )
    });

    // Переключаем линзы и область действия через кнопки панели.
    for button in ["lens-size", "lens-incoming", "lens-outgoing", "lens-scope"] {
        ui.click(button);
        ui.wait_for(|view, cx| view.canvas.read(cx).lens().is_some());
        ui.frame(|view, window, cx| {
            assert!(window.find("lens-legend").visible());
            let maximum = view.canvas.read(cx).lens().unwrap().maximum();
            let expected = if button == "lens-size" { 12 } else { 0 };
            assert_eq!(maximum, Some((&file, expected)));
            if button == "lens-scope" {
                assert!(
                    window
                        .within("lens-controls")
                        .find_by_label("Scope: src/")
                        .visible()
                );
            }
            assert!(Arc::ptr_eq(
                &snapshot,
                view.canvas.read(cx).snapshot().unwrap()
            ));
        });
    }
    ui.click("lens-clear");

    // Сброс снимает слой и не изменяет состояние холста.
    ui.frame(|view, window, cx| {
        let canvas = view.canvas.read(cx);
        assert!(window.try_find("lens-legend").is_none());
        assert!(canvas.lens().is_none());
        assert!(Arc::ptr_eq(&snapshot, canvas.snapshot().unwrap()));
        assert_eq!(canvas.state().camera(), &camera);
        assert!(canvas.state().selection().selected_files().eq([&file]));
    });
    Ok(())
}

#[test]
fn removing_scoped_root_recalculates_legend_for_remaining_files() -> anyhow::Result<()> {
    let (storage, mut ui, file) = open_lenses()?;
    let second = storage.path().join("second");
    fs::create_dir(&second)?;
    let content = "fn longer_name() {}\n";
    fs::write(second.join("other.rs"), content)?;
    ui.click("lens-size");
    ui.click("lens-scope");
    ui.wait_for(|view, cx| view.canvas.read(cx).lens().is_some());

    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| view.add_folder(second, cx));
    });
    ui.wait_for(|view, cx| view.documents.len() == 2 && view.canvas.read(cx).lens().is_some());
    ui.frame(|view, _, cx| {
        assert_eq!(
            view.canvas.read(cx).lens().unwrap().maximum(),
            Some((&file, 12))
        );
    });
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.root_action((file.root(), crate::app::roots::RootAction::Remove), cx);
        });
    });
    ui.wait_for(|view, cx| {
        view.documents.len() == 1
            && !view.documents.contains_key(&file)
            && view
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.status().is_terminal())
            && view.canvas.read(cx).lens().is_some()
    });
    ui.frame(|view, window, cx| {
        let remaining = view.documents.keys().next().unwrap();
        let bytes = u64::try_from(content.len()).unwrap();
        assert_eq!(
            view.canvas.read(cx).lens().unwrap().maximum(),
            Some((remaining, bytes))
        );
        assert!(window.find("lens-legend").visible());
    });
    Ok(())
}

#[test]
fn recent_changes_uses_added_and_removed_lines_only_for_roots_with_head() -> anyhow::Result<()> {
    use crate::app::git_lines::{FileChange, Repository};
    use crate::app::shell::NavigationSection;

    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let project = storage.path().join("project");
    fs::create_dir(&project)?;
    fs::write(project.join("edit.rs"), "fn new() {}\nfn extra() {}\n")?;
    let mut ui = Ui::start(dirs, Some(&project));
    ui.wait_for(|view, _| {
        view.documents.len() == 1
            && view
                .snapshot
                .as_ref()
                .is_some_and(|s| s.status().is_terminal())
    });
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.set_navigation(NavigationSection::Lenses, cx);
        });
    });
    ui.click("lens-recent");
    ui.wait_for(|view, cx| view.canvas.read(cx).lens().is_some());
    ui.frame(|view, _, cx| assert!(view.canvas.read(cx).lens().unwrap().maximum().is_none()));

    // Публикуем результат сравнения с HEAD без запуска Git в рабочем репозитории.
    let file = ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            let file = view.documents.keys().next().unwrap().clone();
            let mut data = crate::app::git_lines::WorkingChanges::default();
            data.repositories.insert(
                file.root(),
                Repository {
                    branch: "main".into(),
                    head: Some("a".repeat(40).parse().unwrap()),
                },
            );
            data.files.insert(
                file.clone(),
                FileChange {
                    base: Some("fn old() {}\n".into()),
                    current: view.documents.get(&file).cloned(),
                    hunks: vec![crate::app::git_lines::Hunk {
                        old: 0..1,
                        new: 0..2,
                    }],
                    added: 2,
                    removed: 1,
                    binary: false,
                },
            );
            view.changes
                .replace(crate::app::changes::Changes::new(data));
            view.canvas.update(cx, |_, cx| cx.notify());
            file
        })
    });
    ui.wait_for(|view, cx| {
        view.canvas
            .read(cx)
            .lens()
            .and_then(codeview_canvas::CanvasLens::maximum)
            == Some((&file, 3))
    });
    ui.click("lens-recent");
    ui.frame(|view, _, cx| assert!(view.canvas.read(cx).lens().is_none()));
    Ok(())
}
