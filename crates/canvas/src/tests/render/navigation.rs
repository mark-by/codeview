use super::*;
use codeview_model::{Location, RootRevision};
use gpui_kit::component::ActiveTheme as _;

#[test]
fn navigation_centers_the_source_row_without_exceeding_the_code_text_limit() {
    let target = file("main.rs");
    let source = "fn f() {}\n";
    let hit = location(&target, 3, 1);
    let scene = CanvasScene::from_content(
        content(&target, Some(source), 1),
        Viewport::new(1024., 768.),
    )
    .expect("сцена");
    let (mut app, handle, view) = open_sized_canvas(
        (scene, CanvasState::default(), 2400.),
        None,
        std::convert::identity,
    );
    let limit = 24;
    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            canvas.set_maximum_code_text_size(limit, cx);
        });
    });

    app.update_window(handle, |_, window, cx| {
        view.update(cx, |canvas, cx| canvas.reveal_location(&hit, cx));
        window.render_frame(cx);

        let canvas = view.read(cx);
        let size = f32::from(cx.theme().mono_font_size) * canvas.state().camera().zoom();
        let row = canvas
            .code_card(&target)
            .expect("карточка файла")
            .at(hit.range().start())
            .expect("строка перехода");
        assert!(
            (size - f32::from(limit)).abs() < 0.001,
            "Размер текста {size} px, ожидалось {limit} px",
        );
        assert!((row.center().y() - canvas.viewport_center().y()).abs() < 1.);
        assert!(canvas.has_navigation_highlight());
    })
    .expect("переход к строке");
}

#[test]
fn base_answer_opens_the_shifted_gap_and_centers_the_left_fragment() {
    let file = file("main.rs");
    let base = format!("// старый\r\n{}\tvalue;\r\n", " ".repeat(96));
    let start = base.find("value").unwrap();
    let hit = location(&file, start, 5);
    let text = format!("// вставка\r\n{base}");
    let source = SourceExcerpt::for_path(&text, file.path().as_str()).with_diff(
        Some(Arc::from(base)),
        vec![crate::DiffHunk::from_ranges(0..0, 0..1)],
    );
    let mut delta = GraphDelta::default();
    delta.set_file(
        file.clone(),
        FileGraph::new(ByteSize::new(1), BTreeMap::new()),
    );
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let scene = CanvasScene::new(
        Arc::new(graph),
        [(file.clone(), Arc::new(source))].into(),
        Viewport::new(1024., 768.),
    )
    .unwrap();
    let (mut app, handle, view) = open_canvas(scene, CanvasState::default());
    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            let mut options = canvas.diff_options().clone();
            options.mode = crate::DiffMode::Split;
            options.collapse = true;
            options.context = 0;
            canvas.set_diff_options(options, cx);
            canvas.set_diff_visible(true, cx);
        });
    });
    app.run_until_parked();

    app.update_window(handle, |_, _, cx| {
        let rows = view
            .read(cx)
            .scene
            .as_ref()
            .unwrap()
            .diff_rows(&file)
            .unwrap();
        assert_eq!(rows.expanded_gap(2), Some(1));
        view.update(cx, |canvas, cx| {
            assert!(canvas.reveal_base_answer_location(&hit, cx));
        });
    })
    .unwrap();
    app.run_until_parked();

    app.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let canvas = view.read(cx);
        assert_eq!(
            canvas
                .diff_highlight_for(&NodeId::File(file.clone()))
                .map(|(side, hit)| (side, hit.row)),
            Some((crate::CodeSide::Base, 1)),
        );
        assert!(canvas.diff_options().expanded.contains(&(file.clone(), 1)));
        let card = canvas.code_card(&file).expect("карточка Split");
        let (row, glyph) = card.base_token(hit.range(), 8.).expect("левый фрагмент");
        assert!((row.center().y() - canvas.viewport_center().y()).abs() < 1.);
        assert!(canvas.visible_bounds().intersects(glyph.unwrap()));
    })
    .unwrap();
}

#[test]
fn base_answer_waits_for_the_requested_diff_scene() {
    let file = file("main.rs");
    let hit = location(&file, 3, 1);
    let scene = CanvasScene::from_content(
        content(&file, Some("fn f() {}\n"), 1),
        Viewport::new(1024., 768.),
    )
    .expect("сцена");
    let (mut app, _, view) = open_canvas(scene, CanvasState::default());

    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            let mut options = canvas.diff_options().clone();
            options.mode = crate::DiffMode::Split;
            canvas.set_diff_options(options, cx);
            canvas.set_diff_visible(true, cx);
            assert!(canvas.reveal_base_answer_location(&hit, cx));
            assert!(!canvas.has_navigation_highlight());
        });
    });
    app.run_until_parked();

    app.update(|cx| {
        let canvas = view.read(cx);
        assert_eq!(
            canvas.scene.as_ref().unwrap().diff_mode(),
            crate::DiffMode::Split
        );
        assert_eq!(
            canvas
                .diff_highlight_for(&NodeId::File(file))
                .map(|(side, highlight)| (side, highlight.row)),
            Some((crate::CodeSide::Base, 0)),
        );
    });
}

#[test]
fn base_answer_opens_a_file_deleted_from_the_working_tree() {
    let file = file("removed.rs");
    let text = "// удалён\r\nold_value;\r\n";
    let hit = location(&file, text.find("old_value").unwrap(), "old_value".len());
    let removed = SourceExcerpt::new("").with_diff(
        Some(Arc::from(text)),
        vec![crate::DiffHunk::from_ranges(0..2, 0..0)],
    );
    let content = CanvasContent::new(
        Arc::new(StaticGraph::default()),
        BTreeMap::new(),
        BTreeSet::new(),
    )
    .with_removed([(file.clone(), Arc::new(removed))].into());
    let scene = CanvasScene::from_content(content, Viewport::new(1024., 768.)).unwrap();
    let (mut app, handle, view) = open_canvas(scene, CanvasState::default());

    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            assert!(canvas.reveal_base_answer_location(&hit, cx));
        });
    });
    app.run_until_parked();

    app.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let canvas = view.read(cx);
        assert_eq!(canvas.diff_options().mode, crate::DiffMode::Unified);
        assert_eq!(canvas.base_document(&file), Some(text));
        assert!(canvas.source_excerpt(&file).is_none());
        assert_eq!(
            canvas
                .diff_highlight_for(&NodeId::File(file))
                .map(|(side, highlight)| (side, highlight.row)),
            Some((crate::CodeSide::Base, 1)),
        );
    })
    .unwrap();
}

#[test]
fn folded_navigation_opens_the_body_and_keeps_the_next_method_closed() {
    let target = file("main.rs");
    let range = |a, b| TextRange::new(ByteOffset::new(a), ByteOffset::new(b)).unwrap();
    let source = SourceExcerpt::new("fn f() {\n  g();\n}\nfn g() {\n  work();\n}").with_bodies([
        (range(0, 17), range(3, 4), true, Some(range(7, 17))),
        (range(18, 38), range(21, 22), true, Some(range(25, 38))),
    ]);
    let mut delta = GraphDelta::default();
    delta.set_file(
        target.clone(),
        FileGraph::new(ByteSize::new(38), BTreeMap::new()),
    );
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).unwrap();
    let sources = [(target.clone(), Arc::new(source))].into();
    let scene = CanvasScene::new(Arc::new(graph), sources, Viewport::new(1024., 768.)).unwrap();
    let (mut app, handle, view) = open_canvas(scene, CanvasState::default());
    app.update(|cx| view.update(cx, |canvas, cx| canvas.set_folded(true, cx)));
    app.run_until_parked();
    let location = Location::new(target.clone(), range(11, 12));
    app.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let card = view.read(cx).code_card(&target).unwrap();
        assert_eq!(card.line(0), card.line(1));
        view.update(cx, |canvas, cx| canvas.reveal_location(&location, cx));
    })
    .unwrap();
    app.run_until_parked();
    app.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let card = view.read(cx).code_card(&target).unwrap();
        assert_ne!(card.line(0), card.line(1));
        assert_eq!(card.line(3), card.line(4));
        assert!(view.read(cx).has_navigation_highlight());
    })
    .unwrap();
}

#[test]
fn restore_view_resolves_hidden_source_before_layout_finishes() {
    // Arrange: в предыдущем виде исходник скрыт.
    let Fixture {
        scene, state, a, ..
    } = fixture(CanvasMode::Graph, true);
    let expected = scene.source(&a).expect("видимый исходник").clone();
    let (mut app, _, view) = open_canvas(scene, state);
    let mut hidden = crate::CanvasVisibility::default();
    hidden.hide_code(a.root());
    app.update(|cx| view.update(cx, |canvas, cx| canvas.set_visibility(hidden, cx)));
    app.run_until_parked();

    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            assert!(canvas.scene.as_ref().expect("сцена").source(&a).is_none());
            assert!(canvas.is_fitted());

            // Act: родитель запрашивает символ сразу после восстановления.
            canvas.restore_view((crate::CanvasVisibility::default(), CanvasMode::Graph), cx);
            let source = canvas.source_excerpt(&a).expect("загруженный исходник");

            // Assert: для поиска доступно объявление из скрытого файла.
            assert_eq!(source, &expected);
        });
    });
}

#[test]
fn restore_view_observers_only_receive_saved_camera_and_mode() {
    // Arrange: наблюдатель записывает каждое изменение холста.
    let Fixture { scene, state, .. } = fixture(CanvasMode::Graph, true);
    let (mut app, _, view) = open_canvas(scene, state);
    let observations = app.update(|cx| {
        cx.new(|cx| {
            cx.observe(&view, |seen: &mut Vec<_>, canvas, cx| {
                let canvas = canvas.read(cx);
                seen.push((*canvas.state().camera(), canvas.mode()));
            })
            .detach();
            Vec::new()
        })
    });

    // Act: сохранённая камера отличается от общего плана обоих режимов.
    let saved = app.update(|cx| {
        view.update(cx, |canvas, cx| {
            canvas
                .state_mut()
                .camera_mut()
                .pan_by(CanvasDelta::new(73., 19.));
            let camera = *canvas.state().camera();
            canvas.restore_view(
                (crate::CanvasVisibility::default(), CanvasMode::TreeMap),
                cx,
            );
            camera
        })
    });
    app.run_until_parked();

    // Assert: ни одно уведомление не содержит прежний режим или временный масштаб.
    app.update(|cx| {
        let (first, rest) = observations
            .read(cx)
            .split_first()
            .expect("уведомление GPUI");
        assert_eq!(*first, (saved, CanvasMode::TreeMap));
        assert!(rest.iter().all(|observed| observed == first));
    });
}

#[test]
fn restore_view_keeps_saved_state_after_background_layout_and_resize() {
    // Arrange: до восстановления пользователь перешёл к строке другого файла.
    let Fixture {
        scene,
        state,
        a,
        b,
        src,
        ..
    } = fixture(CanvasMode::Graph, false);
    let (mut app, _, view) = open_canvas(scene, state);
    let saved = app.update(|cx| {
        view.update(cx, |canvas, cx| {
            canvas.reveal_location(&location(&a, 0, 3), cx);
            assert!(canvas.has_navigation_highlight());
            let state = canvas.state_mut();
            state.selection_mut().replace_file(b.clone());
            state
                .filters_mut()
                .display_mut()
                .set_dependencies_visible(false);
            state.camera_mut().pan_by(CanvasDelta::new(52., 31.));
            let camera = *state.camera();

            // Act: скрываем исходники и переключаем режим при восстановлении.
            let mut visibility = crate::CanvasVisibility::default();
            visibility.hide_code(a.root());
            canvas.restore_view((visibility, CanvasMode::TreeMap), cx);
            assert_eq!(canvas.mode(), CanvasMode::TreeMap);
            assert!(!canvas.has_navigation_highlight());
            camera
        })
    });
    app.run_until_parked();

    // Assert: новая сцена опубликована, а камера и выбор остались прежними.
    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            assert!(canvas.scene.as_ref().expect("сцена").source(&a).is_none());
            canvas.resize_viewport(Viewport::new(800., 600.), cx);
            assert_eq!(canvas.state().camera(), &saved);
            assert_eq!(canvas.mode(), CanvasMode::TreeMap);
            assert!(!canvas.has_navigation_highlight());
            assert!(canvas.state().expansion().is_expanded(&src));
            assert!(!canvas.state().filters().display().dependencies_visible());
            assert!(canvas.state().selection().selected_files().eq([&b]));
        });
    });
}

#[test]
fn restore_view_disables_auto_fit_even_when_saved_camera_matches_overview() {
    // Arrange: сохранённая камера совпадает с общим планом.
    let Fixture { scene, state, .. } = fixture(CanvasMode::Graph, true);
    let (mut app, _, view) = open_canvas(scene, state);
    let saved = app.update(|cx| {
        view.update(cx, |canvas, cx| {
            assert!(canvas.is_fitted());
            let camera = *canvas.state().camera();

            // Act: меняем размер до завершения раскладки.
            canvas.restore_view((crate::CanvasVisibility::default(), CanvasMode::Graph), cx);
            canvas.resize_viewport(Viewport::new(800., 600.), cx);
            assert_eq!(canvas.state().camera(), &camera);
            camera
        })
    });
    app.run_until_parked();

    // Assert: изменение размера не включает автоподбор масштаба.
    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            canvas.resize_viewport(Viewport::new(900., 700.), cx);
            assert_eq!(canvas.state().camera(), &saved);
        });
    });
}

#[test]
fn maximum_zoom_keeps_the_world_point_under_the_pointer() {
    // Arrange: указатель смещён от центра холста по обеим осям.
    let Fixture { scene, state, .. } = fixture(CanvasMode::Graph, true);
    let (mut app, handle, view) = open_canvas(scene, state);
    app.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let pointer = CanvasPoint::new(319., 213.);
        move_pointer(window, cx, (pointer, Modifiers::default()));
        let before = *view.read(cx).state().camera();

        // Act: клавиша F включает максимальный масштаб.
        window.press("f", cx);

        // Assert: координаты под указателем не меняются.
        let after = view.read(cx).state().camera();
        assert!((after.zoom() - 16.).abs() < 0.001);
        for (position, old, new) in [
            (pointer.x(), before.offset().x(), after.offset().x()),
            (pointer.y(), before.offset().y(), after.offset().y()),
        ] {
            let world = (position - old) / before.zoom();
            assert!((world.mul_add(after.zoom(), new) - position).abs() < 0.01);
        }
    })
    .expect("Окно холста");
}

fn content(file: &FileId, text: Option<&str>, revision: u64) -> CanvasContent {
    let mut delta = GraphDelta::default();
    delta.set_file(
        file.clone(),
        FileGraph::new(ByteSize::new(1024), BTreeMap::new()),
    );
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).expect("граф");
    let sources = text
        .map(|s| (file.clone(), Arc::new(SourceExcerpt::new(s))))
        .into_iter()
        .collect();
    CanvasContent::new(Arc::new(graph), sources, BTreeSet::new())
        .with_revision(RootRevision::new(revision))
}

#[test]
fn double_click_from_two_percent_keeps_nested_file_at_center() {
    // Arrange: карточка из 33 строк в раскрытой папке при масштабе 2 %.
    let target = file("src/main.rs");
    let text = "fn f() {}\n".repeat(33);
    let scene =
        CanvasScene::from_content(content(&target, Some(&text), 1), Viewport::new(1024., 768.))
            .expect("сцена");
    let mut state = CanvasState::default();
    state
        .expansion_mut()
        .expand(FolderId::new(target.root(), "src".parse().expect("src")));
    let (mut app, handle, view) = open_canvas(scene, state);
    app.update_window(handle, |_, window, cx| {
        let center = CanvasPoint::new(512., 384.);
        view.update(cx, |canvas, cx| {
            let camera = canvas.state_mut().camera_mut();
            camera.zoom_at(center, 0.02 / camera.zoom());
            canvas.refresh(cx);
        });
        window.render_frame(cx);
        let node = NodeId::File(target);
        let point_on_file = view
            .read(cx)
            .snapshot()
            .expect("кадр")
            .nodes()
            .iter()
            .find(|item| item.id() == &node)
            .expect("карточка")
            .bounds()
            .center();

        // Act: первый клик меняет выбор, второй должен вписать файл.
        click(window, cx, (point_on_file, Modifiers::default()));
        window.dispatch_event(
            MouseDownEvent {
                position: point(px(point_on_file.x()), px(point_on_file.y())),
                button: MouseButton::Left,
                click_count: 2,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);

        // Assert: в центре остаётся файл, а не только рамка папки.
        let canvas = view.read(cx);
        assert_eq!(
            canvas.snapshot().expect("кадр").hit_test(center),
            Some(&node)
        );
        assert!(canvas.state().camera().zoom() > 0.9);
    })
    .expect("двойной клик по миниатюре");
}

fn location(file: &FileId, start: usize, len: usize) -> Location {
    let byte = |n| ByteOffset::new(u32::try_from(n).expect("смещение"));
    let end = start.checked_add(len).expect("конец диапазона");
    Location::new(
        file.clone(),
        TextRange::new(byte(start), byte(end)).expect("диапазон"),
    )
}

#[test]
fn folder_chevron_opens_on_one_click_and_retains_overview_fit() {
    let Fixture {
        scene, state, src, ..
    } = fixture(CanvasMode::Graph, false);
    let (mut app, handle, view) = open_canvas(scene, state);
    app.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let id = NodeId::Folder(src.clone());
        let folder = view
            .read(cx)
            .snapshot()
            .unwrap()
            .nodes()
            .iter()
            .find(|node| node.id() == &id)
            .unwrap()
            .bounds();
        let chevron = CanvasPoint::new(folder.origin().x() + 14., folder.origin().y() - 12.);
        let toggle = format!("folder-toggle:{}:src", src.root().as_uuid());
        assert!(window.find(toggle).visible());
        click(window, cx, (chevron, Modifiers::default()));
        let canvas = view.read(cx);
        assert!(canvas.state().expansion().is_expanded(&src));
        assert!(canvas.is_fitted());
    })
    .unwrap();
}

#[test]
fn navigation_reaches_last_column_and_paints_the_original_logical_row() {
    let text = format!("{}needle", "x\n".repeat(12_000));
    let (scene, state, ids) = crate::canvas::tests::layout::graph_scene([
        ("generated.go", text.clone()),
        ("a.go", "a".into()),
        ("b.go", "b".into()),
        ("c.go", "c".into()),
        ("d.go", "d".into()),
        ("e.go", "e".into()),
    ]);
    let NodeId::File(target) = &ids[0] else {
        panic!("Ожидался файл")
    };
    let hit = location(target, text.len() - 6, 6);
    let painted = Rc::new(Cell::new(None));
    let observed = Rc::clone(&painted);
    let (mut app, handle, view) = open_configured_canvas((scene, state), None, move |v| {
        v.with_code_targets(move |_, row, _| {
            if row.index() == 12_000 {
                observed.set(row.glyph_bounds(0..6));
            }
            vec![]
        })
    });
    app.update_window(handle, |_, window, cx| {
        view.update(cx, |canvas, cx| canvas.reveal_location(&hit, cx));
        window.render_frame(cx);
        let card = view.read(cx).code_card(target).unwrap();
        let last = card.at(hit.range().start()).unwrap();
        assert!(last.origin().x() > card.line(0).origin().x());
        assert!((last.center().y() - 384.).abs() < 1.);
        let glyphs = painted.get().expect("Последняя строка не нарисована");
        assert!((f32::from(glyphs.center().y) - 384.).abs() < 2.);
        assert!(glyphs.left() >= px(0.) && glyphs.right() <= px(1024.));
    })
    .unwrap();
}

#[test]
fn navigation_centers_wrapped_match_in_collapsed_file_and_virtualizes_rows() {
    // Arrange: совпадение во второй части последней строки свёрнутого файла.
    let target = file("src/nested/main.rs");
    let text = format!(
        "{}{}\t猫 needle needle",
        "ё\r\n".repeat(10_000),
        "a".repeat(100)
    );
    let hit = location(&target, text.rfind("needle").expect("слово"), 6);
    let scene =
        CanvasScene::from_content(content(&target, Some(&text), 1), Viewport::new(1024., 768.))
            .expect("сцена");
    let seen = Rc::new(Cell::new(0));
    let fragment = Rc::new(Cell::new(None));
    let counter = Rc::clone(&seen);
    let last = Rc::clone(&fragment);
    let (mut app, handle, view) =
        open_configured_canvas((scene, CanvasState::default()), None, move |v| {
            v.with_code_targets(move |_, row, _| {
                counter.set(counter.get() + 1);
                if row.index() == 10_000 {
                    last.set(Some(row.fragment_offset()));
                }
                vec![]
            })
        });
    app.update_window(handle, |_, window, cx| {
        // Act: переходим прямо из обзора без ручного раскрытия папок.
        view.update(cx, |canvas, cx| canvas.reveal_location(&hit, cx));
        window.render_frame(cx);

        // Assert: в центре нужная строка. Холст формирует только видимые строки.
        let canvas = view.read(cx);
        let row = canvas
            .code_card(&target)
            .expect("файл раскрыт")
            .at(hit.range().start())
            .expect("строка");
        assert!((row.center().y() - 384.).abs() < 1., "{row:?}");
        assert_eq!(fragment.get(), Some(100));
        assert!(seen.get() < 50, "видимых строк: {}", seen.get());
    })
    .expect("переход к совпадению");
}

#[test]
fn navigation_centers_each_occurrence_on_its_own_glyphs() {
    // Arrange: обе цели за левым краем узкого окна. Проверяем центр по глифам слоя символов.
    const WIDTH: f32 = 240.;
    let target = file("main.rs");
    let text = "a\r\n\t猫 foo\tfoo";
    let scene =
        CanvasScene::from_content(content(&target, Some(text), 1), Viewport::new(WIDTH, 768.))
            .expect("сцена");
    let centers = Rc::new(Cell::new(None));
    let observed = Rc::clone(&centers);
    let (mut app, handle, view) =
        open_sized_canvas((scene, CanvasState::default(), WIDTH), None, move |v| {
            v.with_code_targets(move |_, row, _| {
                if row.index() == 1 {
                    let center =
                        |range| f32::from(row.glyph_bounds(range).expect("глифы").center().x);
                    observed.set(Some([center(5..8), center(9..12)]));
                }
                vec![]
            })
        });
    app.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        for (i, (start, word)) in text.match_indices("foo").enumerate() {
            // Act: переходим между совпадениями, не меняя строку.
            centers.set(None);
            let hit = location(&target, start, word.len());
            view.update(cx, |canvas, cx| canvas.reveal_location(&hit, cx));
            window.render_frame(cx);
            // Assert: в центре только выбранное слово.
            let [first, second] = centers.get().expect("видимая строка");
            let (selected, other) = if i == 0 {
                (first, second)
            } else {
                (second, first)
            };
            let center = WIDTH * 0.5;
            assert!((selected - center).abs() < 1., "{first}, {second}");
            assert!((other - center).abs() > 10.);
        }
    })
    .expect("совпадения");
}

#[test]
fn navigation_does_not_pan_when_match_is_visible_in_a_clipped_card() {
    // Arrange: карточка шире окна, но слово правее центра всё ещё видно.
    let target = file("main.rs");
    let text = format!("{}foo", "a".repeat(63));
    let scene =
        CanvasScene::from_content(content(&target, Some(&text), 1), Viewport::new(240., 768.))
            .expect("сцена");
    let (mut app, handle, view) = open_sized_canvas(
        (scene, CanvasState::default(), 240.),
        None,
        std::convert::identity,
    );
    app.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        // Act: переходим к видимому слову.
        let hit = location(&target, 63, 3);
        view.update(cx, |canvas, cx| canvas.reveal_location(&hit, cx));
        window.render_frame(cx);
        // Assert: края карточки обрезаны поровну.
        let canvas = view.read(cx);
        let row = canvas
            .code_card(&target)
            .expect("файл")
            .at(hit.range().start())
            .expect("строка");
        assert!(row.width() > 240.);
        assert!((row.center().x() - 120.).abs() < 1., "{row:?}");
    })
    .expect("видимое совпадение");
}

#[test]
fn pending_navigation_only_follows_the_original_revision() {
    for revision in [1, 2] {
        // Arrange: граф уже есть, а исходник ещё не загружен.
        let target = file("src/main.rs");
        let scene =
            CanvasScene::from_content(content(&target, None, 1), Viewport::new(1024., 768.))
                .expect("сцена");
        let (mut app, handle, view) = open_canvas(scene, CanvasState::default());
        app.update_window(handle, |_, _, cx| {
            let hit = location(&target, 2, 3);
            view.update(cx, |canvas, cx| canvas.reveal_location(&hit, cx));
            assert!(!view.read(cx).has_navigation_highlight());
            // Act: публикуем полный снимок с тем же путём.
            let ready = content(&target, Some("a\nfoo"), revision);
            view.update(cx, |canvas, cx| canvas.set_content(ready, cx));
            // Assert: новая версия не наследует даже формально допустимый диапазон.
            let canvas = view.read(cx);
            assert_eq!(canvas.has_navigation_highlight(), revision == 1);
            assert_eq!(canvas.code_card(&target).is_some(), revision == 1);
        })
        .expect("догрузка");
    }
}

#[test]
fn same_revision_preserves_user_pan_after_navigation() {
    // Arrange: после перехода пользователь переместил камеру.
    let target = file("main.rs");
    let ready = content(&target, Some("foo"), 1);
    let scene =
        CanvasScene::from_content(ready.clone(), Viewport::new(1024., 768.)).expect("сцена");
    let (mut app, handle, view) = open_canvas(scene, CanvasState::default());
    app.update_window(handle, |_, _, cx| {
        view.update(cx, |canvas, cx| {
            canvas.reveal_location(&location(&target, 0, 3), cx);
            canvas
                .state_mut()
                .camera_mut()
                .pan_by(CanvasDelta::new(120., 60.));
            let camera = *canvas.state().camera();
            // Act: новая геометрия того же снимка не должна повторить переход.
            canvas.set_content(ready, cx);
            assert!(canvas.has_navigation_highlight());
            canvas.clear_navigation_highlight(cx);
            // Assert: ни публикация, ни снятие подсветки не двигают камеру.
            assert_eq!(*canvas.state().camera(), camera);
            assert!(!canvas.has_navigation_highlight());
        });
    })
    .expect("сохранение камеры");
}

#[test]
fn stale_or_split_utf8_range_never_moves_camera() {
    // Arrange: байты внутри многобайтного символа и за концом документа.
    let target = file("main.rs");
    let scene =
        CanvasScene::from_content(content(&target, Some("猫x"), 1), Viewport::new(1024., 768.))
            .expect("сцена");
    let (mut app, handle, view) = open_canvas(scene, CanvasState::default());
    app.update_window(handle, |_, _, cx| {
        let camera = *view.read(cx).state().camera();
        for (start, len) in [(0, 2), (1, 2), (3, 5)] {
            // Act: передаём устаревшие смещения.
            let hit = location(&target, start, len);
            view.update(cx, |canvas, cx| canvas.reveal_location(&hit, cx));
            // Assert: нет ложного перехода и подсветки другого текста.
            assert!(!view.read(cx).has_navigation_highlight());
            assert_eq!(*view.read(cx).state().camera(), camera);
        }
    })
    .expect("неверный диапазон");
}
