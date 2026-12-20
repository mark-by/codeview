use std::collections::BTreeSet;

use super::*;

fn visible_files(canvas: &CanvasView) -> BTreeSet<FileId> {
    canvas
        .snapshot()
        .expect("кадр")
        .nodes()
        .iter()
        .filter_map(|node| node.id().file())
        .cloned()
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

#[test]
fn explanation_click_expands_only_the_selected_gap_and_keeps_source_anchors() {
    let a = file("main.rs");
    let text = "pub fn run() {\n    let count = 42;\n    // call\n    use_count(count);\n}";
    let content = explanation_content([(&a, SourceExcerpt::new(text))]);
    let scene = CanvasScene::from_content(content, Viewport::new(1024., 768.)).expect("сцена");
    let (mut app, handle, view) = open_canvas(scene, CanvasState::default());
    let start = u32::try_from(text.find("use_count").expect("вызов")).expect("смещение");
    let location = codeview_model::Location::new(
        a.clone(),
        TextRange::new(ByteOffset::new(start), ByteOffset::new(start + 9))
            .expect("диапазон вызова"),
    );
    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            canvas.set_note_explanation(
                ([a.clone()].into(), [(a.clone(), vec![1..=1, 4..=4])].into()),
                cx,
            );
        });
    });
    app.run_until_parked();

    let after_click = app
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let canvas = view.read(cx);
            let symbol_before = canvas
                .note_symbol_anchor(&location, cx)
                .expect("видимый символ");
            let id = gpui_kit::SharedString::from(format!(
                "note-gap:{}:{}:1",
                a.root().as_uuid(),
                a.path().as_str()
            ));
            assert!(window.find(id.clone()).visible());
            window.click(id, cx);
            symbol_before
        })
        .expect("тестовое окно");
    app.run_until_parked();

    app.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let canvas = view.read(cx);
        let rows = canvas.scene.as_ref().unwrap().diff_rows(&a).unwrap();
        assert_eq!(rows.logical_row(1), Some(1));
        assert_eq!(rows.expanded_gap(1), None);
        assert_eq!(rows.expanded_gap(4), Some(4));
        let symbol = canvas
            .note_symbol_anchor(&location, cx)
            .expect("исходный якорь");
        assert!((symbol.origin().y() - after_click.origin().y() - symbol.height()).abs() < 0.01);
    })
    .expect("кадр после раскрытия");
}

#[test]
fn explanation_refresh_and_switch_reproject_rows_for_the_same_files() {
    let a = file("main.rs");
    let b = file("README.md");
    let files: BTreeSet<_> = [a.clone(), b.clone()].into();
    let content = |text| {
        explanation_content([
            (&a, SourceExcerpt::new(text)),
            (&b, SourceExcerpt::new("coleaf")),
        ])
    };
    let scene = CanvasScene::from_content(content("one\ntwo\nthree"), Viewport::new(1024., 768.))
        .expect("сцена");
    let (mut app, _, view) = open_canvas(scene, CanvasState::default());
    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            let ranges = [(a.clone(), std::iter::once(2..=2).collect())].into();
            canvas.set_note_explanation((files.clone(), ranges), cx);
        });
    });
    app.run_until_parked();

    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            canvas.set_content(content("one\nupdated\nthree"), cx);
        });
    });
    app.update(|cx| {
        let scene = view.read(cx).scene.as_ref().expect("новая сцена");
        let rows = scene.diff_rows(&a).expect("диапазон после обновления");
        assert_eq!(rows.logical_row(1), Some(1));
        let Some(crate::DiffRow::Code {
            right: Some(cell), ..
        }) = rows.rows().get(1)
        else {
            panic!("исходная строка 2");
        };
        assert_eq!(cell.text(), "updated");
        assert_eq!(scene.source(&b).unwrap().lines().len(), 1);
        assert!(scene.diff_rows(&b).is_none());
    });

    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            let ranges = [(a.clone(), std::iter::once(3..=3).collect())].into();
            canvas.set_note_explanation((files, ranges), cx);
        });
    });
    app.run_until_parked();
    app.update(|cx| {
        let scene = view.read(cx).scene.as_ref().expect("сцена второй заметки");
        let rows = scene.diff_rows(&a).expect("диапазон второй заметки");
        assert_eq!(rows.expanded_gap(1), Some(0));
        assert_eq!(rows.logical_row(1), Some(2));
    });
}

#[test]
fn leaving_explanation_restores_camera_filters_folding_and_split_diff() {
    let a = file("main.rs");
    let text = SourceExcerpt::new("keep\nnew\nend").with_diff(
        Some(Arc::from("keep\nold\nend")),
        vec![crate::DiffHunk::from_ranges(1..2, 1..2)],
    );
    let content = explanation_content([(&a, text)]);
    let scene = CanvasScene::from_content(content, Viewport::new(1024., 768.)).expect("сцена");
    let (mut app, _, view) = open_canvas(scene, CanvasState::default());
    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            canvas.set_folded(true, cx);
            let mut options = canvas.diff_options().clone();
            options.mode = crate::DiffMode::Split;
            canvas.set_diff_options(options, cx);
            canvas.set_diff_visible(true, cx);
        });
    });
    app.run_until_parked();
    let original = app.update(|cx| {
        view.update(cx, |canvas, cx| {
            canvas.set_dependencies_visible(false, cx);
            canvas
                .state_mut()
                .camera_mut()
                .pan_by(CanvasDelta::new(17., 11.));
            let original = canvas.state().checkpoint();
            let ranges = [(a.clone(), std::iter::once(2..=2).collect())].into();
            canvas.set_note_explanation(([a.clone()].into(), ranges), cx);
            original
        })
    });
    app.run_until_parked();
    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            assert!(canvas.base_source_excerpt(&a).is_none());
            canvas.set_folded(false, cx);
            canvas.set_dependencies_visible(true, cx);
            canvas.set_note_files(None, cx);
        });
    });
    app.run_until_parked();
    app.update(|cx| {
        let canvas = view.read(cx);
        assert_eq!(canvas.state().camera(), original.camera());
        assert_eq!(canvas.state().filters(), original.filters());
        assert!(canvas.folded());
        let scene = canvas.scene.as_ref().expect("прежняя сцена");
        assert_eq!(scene.diff_mode(), crate::DiffMode::Split);
        assert!(canvas.base_source_excerpt(&a).is_some());
    });
}

fn explanation_content<const N: usize>(sources: [(&FileId, SourceExcerpt); N]) -> CanvasContent {
    let mut delta = GraphDelta::default();
    let sources = sources
        .into_iter()
        .map(|(file, source)| {
            delta.set_file(
                file.clone(),
                FileGraph::new(ByteSize::new(1), BTreeMap::new()),
            );
            (file.clone(), Arc::new(source))
        })
        .collect();
    let mut graph = StaticGraph::default();
    graph
        .apply(GraphRevision::INITIAL, delta)
        .expect("граф примера");
    CanvasContent::new(Arc::new(graph), sources, BTreeSet::new())
}
