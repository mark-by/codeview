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
fn pan_returning_to_origin_never_opens_a_menu() {
    for (tool, button) in [
        (CanvasTool::Select, MouseButton::Right),
        (CanvasTool::Move, MouseButton::Left),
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
            window.pointer_move(point(px(980.), px(40.)), Some(button), cx);
            assert_ne!(view.read(cx).state().camera().offset(), before);
            window.pointer_move(start, Some(button), cx);
            window.pointer_up(start, button, cx);
        })
        .expect("перенос холста");
        cx.run_until_parked();
        // Assert: совпадение координат нажатия и отпускания не означает клик.
        assert!(requests.borrow().is_empty());
    }
}
