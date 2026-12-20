use gpui_kit::test::TestEventExt as _;

use super::*;
use crate::canvas::tests::layout::graph_scene;

#[test]
fn middle_drag_moves_canvas_over_a_code_target_without_selecting_it() {
    let (scene, state, _) = graph_scene([("main.rs", "fn run() {\n    work();\n}\n".into())]);
    let position = Rc::new(Cell::new(None));
    let observed = Rc::clone(&position);
    let released = Rc::new(Cell::new(false));
    let target_released = Rc::clone(&released);
    let (mut app, handle, view) = open_configured_canvas((scene, state), None, move |canvas| {
        canvas.with_code_targets(move |_, row, _| {
            if row.index() != 1 {
                return Vec::new();
            }
            observed.set(row.glyph_bounds(4..8).map(|bounds| bounds.center()));
            let released = Rc::clone(&target_released);
            let target = div()
                .size_full()
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .on_mouse_up(MouseButton::Middle, move |_, _, cx| {
                    released.set(true);
                    cx.stop_propagation();
                })
                .on_mouse_move(|_, _, cx| cx.stop_propagation());
            vec![(4..8, target.into_any_element())]
        })
    });

    app.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let start = position.get().expect("цель над вызовом work");
        let end = start + point(px(4.), px(2.));
        let before = *view.read(cx).state().camera();
        let revision = view.read(cx).snapshot().expect("кадр").revision();

        // Если жест начался вне холста, отпускание получает элемент под указателем.
        window.pointer_up(start, MouseButton::Middle, cx);
        assert!(released.replace(false));

        window.pointer_down(start, MouseButton::Middle, cx);
        window.pointer_move(end, Some(MouseButton::Middle), cx);
        window.pointer_up(end, MouseButton::Middle, cx);
        assert!(!released.get(), "Жест холста не должен активировать код");

        let canvas = view.read(cx);
        let offset = before.offset();
        let expected = CanvasDelta::new(offset.x() + 4., offset.y() + 2.);
        assert_eq!(canvas.state().camera().offset(), expected);
        assert_eq!(
            canvas.state().camera().zoom().to_bits(),
            before.zoom().to_bits()
        );
        assert_eq!(canvas.snapshot().expect("кадр").revision(), revision);
        assert!(!canvas.state().selection().has_selection());
    })
    .expect("перемещение над кодом");
}

#[test]
fn middle_drag_from_background_continues_outside_and_ends_on_release_there() {
    let Fixture {
        scene, state, a, ..
    } = fixture(CanvasMode::Graph, true);
    let (mut app, handle, view) = open_canvas(scene, state);

    app.update_window(handle, |_, window, cx| {
        view.update(cx, |canvas, cx| {
            canvas.update_selection(|selection| selection.replace_file(a.clone()), cx);
        });
        window.render_frame(cx);
        let start = point(px(990.), px(40.));
        let outside = point(px(1040.), px(55.));
        let canvas = view.read(cx);
        let start_on_canvas = CanvasPoint::new(start.x.into(), start.y.into());
        assert_eq!(
            canvas.snapshot().expect("кадр").hit_test(start_on_canvas),
            None
        );
        let before = canvas.state().camera().offset();

        window.pointer_down(start, MouseButton::Middle, cx);
        window.pointer_move(outside, Some(MouseButton::Middle), cx);
        let expected = CanvasDelta::new(before.x() + 50., before.y() + 15.);
        assert_eq!(view.read(cx).state().camera().offset(), expected);
        window.pointer_up(outside, MouseButton::Middle, cx);

        // Новое нажатие снаружи не должно возобновить завершённый жест.
        window.pointer_down(outside, MouseButton::Middle, cx);
        window.pointer_move(start, Some(MouseButton::Middle), cx);
        window.pointer_up(start, MouseButton::Middle, cx);
        let state = view.read(cx).state();
        assert_eq!(state.camera().offset(), expected);
        assert!(state.selection().selected_files().eq([&a]));
    })
    .expect("перемещение с выходом за пределы холста");
}
