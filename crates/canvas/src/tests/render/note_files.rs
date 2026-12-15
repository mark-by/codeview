use std::collections::BTreeSet;

use super::*;

fn visible_files(canvas: &CanvasView) -> BTreeSet<FileId> {
    canvas
        .snapshot()
        .expect("кадр")
        .nodes()
        .iter()
        .filter_map(|node| match node.id() {
            NodeId::File(file) => Some(file.clone()),
            NodeId::Folder(_) => None,
        })
        .collect()
}

#[test]
fn note_files_restore_first_filtered_view_after_switching_notes() {
    // Arrange: папка src свёрнута, дерево и фильтр изменений оставляют только c.
    let Fixture {
        scene,
        mut state,
        a,
        b,
        c,
        other,
        ..
    } = fixture(CanvasMode::Graph, false);
    state.expansion_mut().expand(other);
    let (mut app, _, view) = open_canvas(scene, state);
    let mut visibility = crate::CanvasVisibility::new(&[a.path().clone()].into(), false);
    visibility.only_changed(Arc::new([c.clone()].into()));
    app.update(|cx| view.update(cx, |canvas, cx| canvas.set_visibility(visibility, cx)));
    app.run_until_parked();
    let original = app.update(|cx| {
        view.update(cx, |canvas, cx| {
            let state = canvas.state_mut();
            state.camera_mut().pan_by(CanvasDelta::new(8., 4.));
            state.selection_mut().replace_file(c.clone());
            state.filters_mut().layout_mut().set_code_files_only(true);
            let original = state.checkpoint();
            canvas.set_note_files(Some([a.clone()].into()), cx);
            original
        })
    });
    app.run_until_parked();

    // Act: меняем режим и выделение внутри первой заметки, затем открываем вторую.
    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            assert_eq!(visible_files(canvas), [a.clone()].into());
            canvas.set_mode(CanvasMode::TreeMap, cx);
            canvas.state_mut().selection_mut().replace_file(a);
            canvas.set_dependencies_visible(false, cx);
            canvas.set_visibility(crate::CanvasVisibility::new(&BTreeSet::new(), true), cx);
            canvas.set_note_files(Some([b.clone()].into()), cx);
        });
    });
    app.run_until_parked();
    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            assert_eq!(visible_files(canvas), [b].into());
            let (mode, saved) = canvas.persistent_view();
            assert_eq!(mode, CanvasMode::Graph);
            assert_eq!(saved.camera(), original.camera());
            assert_eq!(saved.filters(), original.filters());
            assert_eq!(saved.expansion(), original.expansion());
            assert!(saved.selection().selected_files().eq([&c]));
            canvas.set_note_files(None, cx);
        });
    });
    app.run_until_parked();

    // Assert: камера, выделение и фильтры вернулись к состоянию до первой заметки.
    app.update(|cx| {
        let canvas = view.read(cx);
        assert_eq!(canvas.mode(), CanvasMode::Graph);
        assert_eq!(canvas.state().camera(), original.camera());
        assert_eq!(canvas.state().filters(), original.filters());
        assert_eq!(canvas.state().expansion(), original.expansion());
        assert!(canvas.state().selection().selected_files().eq([&c]));
        assert_eq!(visible_files(canvas), [c].into());
    });
}

#[test]
fn note_files_empty_set_is_not_exit_and_reentry_uses_new_camera() {
    // Arrange: пустой набор не должен показывать весь проект.
    let Fixture {
        scene, state, a, ..
    } = fixture(CanvasMode::Graph, true);
    let (mut app, _, view) = open_canvas(scene, state);
    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            canvas.set_note_files(Some(BTreeSet::new()), cx);
        });
    });
    app.run_until_parked();

    // Act: повторный вход и выход до завершения фоновой раскладки.
    let camera = app.update(|cx| {
        view.update(cx, |canvas, cx| {
            assert!(visible_files(canvas).is_empty());
            canvas.set_note_files(None, cx);
            let camera = canvas.state_mut().camera_mut();
            camera.pan_by(CanvasDelta::new(17., 11.));
            let expected = *camera;
            canvas.set_note_files(Some([a].into()), cx);
            canvas.set_note_files(None, cx);
            expected
        })
    });
    app.run_until_parked();

    // Assert: опоздавшее задание не заменило исходную сцену и новую камеру.
    app.update(|cx| {
        let canvas = view.read(cx);
        assert_eq!(*canvas.state().camera(), camera);
        assert_eq!(visible_files(canvas).len(), 3);
    });
}
