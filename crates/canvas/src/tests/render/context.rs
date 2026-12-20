use std::cell::RefCell;

use gpui_kit::{Entity, Pixels, Point, test::TestEventExt as _};

use super::*;
use crate::{CanvasContextRequested, CanvasContextTarget};

type Requests = Rc<RefCell<Vec<(Point<Pixels>, CanvasContextTarget)>>>;

fn listen(cx: &mut HeadlessAppContext, view: &Entity<CanvasView>) -> Requests {
    let requests = Requests::default();
    let received = Rc::clone(&requests);
    cx.update(|cx| {
        cx.subscribe(view, move |_, event: &CanvasContextRequested, _| {
            received
                .borrow_mut()
                .push((event.position(), event.target().clone()));
        })
        .detach();
    });
    requests
}

fn right_click(window: &mut Window, cx: &mut App, position: Point<Pixels>) {
    window.pointer_down(position, MouseButton::Right, cx);
    window.pointer_up(position, MouseButton::Right, cx);
}

#[test]
fn right_click_requests_one_menu_per_target_without_changing_selection() {
    // Arrange: свёрнутая папка и файл в соседней раскрытой папке.
    let Fixture {
        scene,
        mut state,
        a,
        other,
        ..
    } = fixture(CanvasMode::Graph, true);
    state.expansion_mut().toggle(other.clone());
    let (mut cx, window, view) = open_canvas(scene, state);
    let requests = listen(&mut cx, &view);
    let expected = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let center = |id: NodeId| {
                let snapshot = view.read(cx).snapshot().expect("кадр");
                let center = snapshot
                    .nodes()
                    .iter()
                    .find(|node| node.id() == &id)
                    .expect("узел")
                    .bounds()
                    .center();
                point(px(center.x()), px(center.y()))
            };
            let cases = [
                (
                    center(NodeId::File(a.clone())),
                    CanvasContextTarget::File(a),
                ),
                (
                    center(NodeId::Folder(other.clone())),
                    CanvasContextTarget::Folder(other),
                ),
                (point(px(990.), px(40.)), CanvasContextTarget::Background),
            ];
            // Act: отправляем события в окно, а не напрямую в обработчик.
            for (position, _) in &cases {
                right_click(window, cx, *position);
            }
            assert!(!view.read(cx).state().selection().has_selection());
            cases
        })
        .expect("клики по холсту");
    cx.run_until_parked();
    // Assert: для каждого клика получаем только одну цель в координатах окна.
    assert_eq!(requests.borrow().as_slice(), expected);
}

#[test]
fn token_wins_over_enclosing_declaration_and_file() {
    // Arrange: в теле run находится вызов work.
    let file = file("main.rs");
    let text = "fn run() {\n    work();\n}";
    let span = |start, end| {
        TextRange::new(ByteOffset::new(start), ByteOffset::new(end)).expect("диапазон")
    };
    let source = SourceExcerpt::new(text).with_blocks([(span(0, 24), span(3, 6), true)]);
    let mut delta = GraphDelta::default();
    delta.set_file(
        file.clone(),
        FileGraph::new(ByteSize::new(24), BTreeMap::new()),
    );
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).expect("граф");
    let sources = [(file.clone(), Arc::new(source))].into();
    let scene =
        CanvasScene::new(Arc::new(graph), sources, Viewport::new(1024., 768.)).expect("сцена");
    let glyph = Rc::new(Cell::new(None));
    let measured = Rc::clone(&glyph);
    let (mut cx, window, view) =
        open_configured_canvas((scene, CanvasState::default()), None, move |canvas| {
            canvas.with_code_targets(move |_, row, _| {
                if row.index() != 1 {
                    return Vec::new();
                }
                measured.set(row.glyph_bounds(4..8).map(|bounds| bounds.center()));
                vec![(4..8, div().size_full().into_any_element())]
            })
        });
    let requests = listen(&mut cx, &view);
    // Act: кликаем по вызову и по телу вне токена.
    let (token, body) = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let token = glyph.get().expect("глифы вызова");
            let body = point(px(512.), token.y);
            right_click(window, cx, token);
            right_click(window, cx, body);
            (token, body)
        })
        .expect("клики по коду");
    cx.run_until_parked();
    // Assert: для тела используем позицию имени функции, для вызова — сам токен.
    let symbol = |start| CanvasContextTarget::Symbol {
        file: file.clone(),
        offset: ByteOffset::new(start),
    };
    assert_eq!(
        requests.borrow().as_slice(),
        [(token, symbol(15)), (body, symbol(3))]
    );
}

#[test]
fn diff_dispatches_a_click_on_a_wrapped_variable_after_an_insertion() {
    let mode = crate::DiffMode::Unified;
    check_diff_click(mode, false);
}

#[test]
fn split_dispatches_clicks_to_both_revisions_after_an_insertion() {
    let mode = crate::DiffMode::Split;
    check_diff_click(mode, false);
}

#[test]
fn changes_dispatches_clicks_when_another_gap_is_collapsed() {
    let mode = crate::DiffMode::Changes;
    check_diff_click(mode, true);
}

fn wrapped_diff_scene(file: &codeview_model::FileId) -> (CanvasScene, usize, usize) {
    let prefix = format!("{}\t", " ".repeat(96));
    let base = format!("// строка\r\n{prefix}value;\r\n// a\r\n// b\r\n// c\r\n");
    let expected_base = base.find("value").expect("базовое смещение");
    let text = format!("// вставка\r\n{base}");
    let expected = text.find("value").expect("рабочее смещение");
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
    (scene, expected, expected_base)
}

fn check_diff_click(mode: crate::DiffMode, collapse: bool) {
    use crate::{CodeSide, DiffMode};

    let file = file("main.rs");
    let (scene, expected, expected_base) = wrapped_diff_scene(&file);
    let measured = Rc::new(Cell::new(None));
    let glyph = Rc::clone(&measured);
    let previous = Rc::new(Cell::new(None));
    let base_glyph = Rc::clone(&previous);
    let frame = Rc::new(RefCell::new(Vec::new()));
    let rendered = Rc::clone(&frame);
    let (mut app, handle, view) = open_sized_canvas(
        (scene, CanvasState::default(), 3000.),
        None,
        move |canvas| {
            canvas.with_code_targets(move |_, row, _| {
                if row.source().text() != "value;" {
                    return Vec::new();
                }
                rendered.borrow_mut().push(row.target_frame());
                let line = row.line_offset().unwrap();
                let offset = line.saturating_add(row.fragment_offset());
                let center = row.glyph_bounds(0..5).map(|bounds| bounds.center());
                if mode == DiffMode::Unified {
                    let base = row.base_line_offset().unwrap();
                    assert_eq!(base.saturating_add(row.fragment_offset()), expected_base);
                }
                match row.side() {
                    CodeSide::Current if offset == expected => measured.set(center),
                    CodeSide::Base if offset == expected_base => previous.set(center),
                    side => panic!("некорректное смещение {offset} стороны {side:?}"),
                }
                vec![(0..5, div().size_full().into_any_element())]
            })
        },
    );
    app.update(|cx| {
        view.update(cx, |canvas, cx| {
            let mut options = canvas.diff_options().clone();
            options.mode = mode;
            options.collapse = collapse;
            canvas.set_diff_options(options, cx);
            canvas.set_diff_visible(true, cx);
        });
    });
    app.run_until_parked();
    app.update(|cx| view.update(cx, CanvasView::fit_all));

    let requests = listen(&mut app, &view);
    let expected = app
        .update_window(handle, |_, window, cx| {
            glyph.set(None);
            base_glyph.set(None);
            let mut draw = || {
                frame.borrow_mut().clear();
                window.render_frame(cx);
                let frames = frame.borrow();
                let first = *frames.first().expect("кадр с целями выбора");
                assert!(frames.iter().all(|other| *other == first));
                first
            };
            let first = draw();
            let second = draw();
            assert!(first != second, "Новый кадр должен сбросить цели выбора");
            let scene = view.read(cx).scene.as_ref().unwrap();
            let rows = scene.diff_rows(&file).unwrap();
            assert_eq!(rows.expanded_gap(3).is_some(), collapse);
            let position = glyph.get().expect("цель переменной в рабочей версии");
            right_click(window, cx, position);
            let mut cases = vec![(
                position,
                CanvasContextTarget::Symbol {
                    file: file.clone(),
                    offset: ByteOffset::new(u32::try_from(expected).unwrap()),
                },
            )];
            if mode == DiffMode::Split {
                let base = base_glyph.get().expect("цель переменной в базовой версии");
                right_click(window, cx, base);
                cases.push((
                    base,
                    CanvasContextTarget::BaseSymbol {
                        file,
                        offset: ByteOffset::new(u32::try_from(expected_base).unwrap()),
                    },
                ));
            }
            cases
        })
        .unwrap();
    assert_eq!(*requests.borrow(), expected);
}

#[test]
fn pan_returning_to_origin_never_opens_a_menu() {
    for (tool, button, move_button) in [
        (CanvasTool::Select, MouseButton::Right, MouseButton::Right),
        // На macOS Ctrl+левая даёт правую кнопку при нажатии и отпускании.
        (CanvasTool::Select, MouseButton::Right, MouseButton::Left),
        (CanvasTool::Move, MouseButton::Left, MouseButton::Left),
    ] {
        // Arrange: перенос начинается на фоне.
        let Fixture {
            scene, mut state, ..
        } = fixture(CanvasMode::Graph, true);
        state.set_tool(tool);
        let (mut cx, window, view) = open_canvas(scene, state);
        let requests = listen(&mut cx, &view);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let start = point(px(950.), px(40.));
            let before = view.read(cx).state().camera().offset();
            // Act: возвращаемся в исходную точку до отпускания кнопки.
            window.pointer_down(start, button, cx);
            window.pointer_move(point(px(980.), px(40.)), Some(move_button), cx);
            assert_ne!(view.read(cx).state().camera().offset(), before);
            window.pointer_move(start, Some(move_button), cx);
            window.pointer_up(start, button, cx);
        })
        .expect("перенос холста");
        cx.run_until_parked();
        // Assert: совпадение координат нажатия и отпускания не означает клик.
        assert!(requests.borrow().is_empty());
    }
}
