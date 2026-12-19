use std::fs;

use codeview_canvas::CanvasStatus;
use codeview_persistence::AppDirectories;

use super::Ui;

#[test]
fn code_only_rebuilds_projection_without_hiding_documents_from_search() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    fs::write(project.path().join("main.rs"), "fn main() {}\n")?;
    fs::write(project.path().join("notes.md"), "# Notes\n")?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, cx| {
        view.documents.len() == 2 && view.canvas.read(cx).status() == CanvasStatus::Ready
    });
    let canvas = ui.frame(|view, _, _| view.canvas.clone());
    for enabled in [true, false] {
        ui.cx.update(|cx| {
            canvas.update(cx, |canvas, cx| canvas.set_code_files_only(enabled, cx));
        });
        ui.wait_for(|view, cx| {
            let canvas = view.canvas.read(cx);
            view.documents.keys().all(|file| {
                canvas.code_card(file).is_some() == (!enabled || file.path().as_str() == "main.rs")
            })
        });
        ui.frame(|view, _, _| {
            assert_eq!(view.documents.len(), 2);
            let search = view.search_index.as_ref().expect("индекс");
            assert!(matches!(
                search.find_paths("notes.md"),
                codeview_search::SearchOutcome::Matches(_)
            ));
        });
    }
    Ok(())
}

#[test]
fn graph_preferences_and_connection_filters_follow_the_workspace() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    fs::write(project.path().join("main.rs"), "fn main() {}\n")?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs.clone(), Some(project.path()));
    ui.wait_for(|view, cx| view.canvas.read(cx).status() == CanvasStatus::Ready);
    let canvas = ui.frame(|view, _, _| view.canvas.clone());
    ui.cx.update(|cx| {
        canvas.update(cx, |canvas, cx| {
            let mut display = *canvas.state().filters().display();
            display.set_highlight_selected_connections(false);
            display.set_show_file_names(false);
            display.set_incoming(false);
            display.set_depth(3);
            display.set_only_selected_paths(true);
            canvas.set_display_filters(display, cx);
            canvas.set_folded(true, cx);
        });
    });
    ui.cx.run_until_parked();
    drop(ui);

    let mut restored = Ui::start(dirs, None);
    restored.wait_for(|view, cx| view.canvas.read(cx).status() == CanvasStatus::Ready);
    restored.frame(|view, _, cx| {
        assert!(view.canvas.read(cx).folded());
        let display = view.canvas.read(cx).state().filters().display();
        assert!(!display.show_file_names());
        assert!(!display.highlight_selected_connections());
        assert!(!display.incoming());
        assert!(display.outgoing());
        assert!(display.only_selected_paths());
        assert_eq!(display.depth(), 3);
    });
    Ok(())
}
