use super::*;
use codeview_model::{Location, RootRevision};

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
        FileGraph::new(ByteSize::new(1024), Default::default()),
    );
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).expect("граф");
    let sources = text
        .map(|s| (file.clone(), Arc::new(SourceExcerpt::new(s))))
        .into_iter()
        .collect();
    CanvasContent::new(Arc::new(graph), sources, Default::default())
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
        click(window, cx, point_on_file, Modifiers::default());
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
    Location::new(
        file.clone(),
        TextRange::new(byte(start), byte(start + len)).expect("диапазон"),
    )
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
    let counter = seen.clone();
    let last = fragment.clone();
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
    let observed = centers.clone();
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
            assert!((selected - WIDTH * 0.5).abs() < 1., "{first}, {second}");
            assert!((other - WIDTH * 0.5).abs() > 10.);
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
