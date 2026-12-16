use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use codeview_graph::{ByteSize, FileGraph, GraphDelta, NodeId, StaticGraph};
use codeview_model::{ByteOffset, GraphRevision, Location, TextRange};
use gpui_kit::assets::Assets;
use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Bounds, Context, Entity, HeadlessAppContext, InputEvent as _, MouseButton, MouseDownEvent,
    MouseMoveEvent, NoopTextSystem, Window, WindowBounds, WindowOptions, div, point, px, size,
};

use crate::{CanvasContent, CanvasRect, CanvasView, SourceExcerpt};

struct Workspace {
    canvas: Entity<CanvasView>,
    width: f32,
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .w(px(self.width))
            .h_full()
            .flex()
            .child(self.canvas.clone())
    }
}

#[derive(Clone, Copy)]
enum Action {
    Reveal,
    FocusSelection,
    RevealLocation,
    DoubleClick,
    StandaloneReveal,
}

#[test]
fn navigation_keeps_the_whole_card_centered_when_the_match_is_near_the_left_edge() {
    check_fit((1536.0, 1256.0), 896.0, Action::RevealLocation);
}

#[test]
fn focusing_a_selected_file_respects_the_workspace_width_limit() {
    check_fit((1536.0, 1256.0), 896.0, Action::FocusSelection);
}

#[test]
fn reveal_keeps_the_previous_file_size_on_a_wider_canvas() {
    check_fit((1536.0, 968.0), 896.0, Action::Reveal);
    check_fit((1536.0, 1256.0), 896.0, Action::Reveal);
    check_fit((1800.0, 1520.0), 1160.0, Action::Reveal);
    check_fit((1536.0, 800.0), 736.0, Action::Reveal);
}

#[test]
fn narrow_window_keeps_the_file_readable_across_the_old_panel_threshold() {
    check_fit((640.0, 360.0), 296.0, Action::Reveal);
    check_fit((641.0, 361.0), 297.0, Action::Reveal);
    check_fit((800.0, 800.0), 436.0, Action::Reveal);
}

#[test]
fn standalone_canvas_uses_the_entire_viewport() {
    check_fit((1024.0, 1024.0), 960.0, Action::StandaloneReveal);
}

#[test]
fn double_click_centers_the_file_without_filling_the_extra_space() {
    check_fit((1536.0, 1256.0), 896.0, Action::DoubleClick);
}

fn file_content(file: &codeview_model::FileId) -> CanvasContent {
    // Arrange: короткий файл, размер которого ограничивает ширина, а не высота.
    let mut delta = GraphDelta::default();
    delta.set_file(
        file.clone(),
        FileGraph::new(ByteSize::new(12), BTreeMap::new()),
    );
    let mut graph = StaticGraph::default();
    graph.apply(GraphRevision::INITIAL, delta).expect("граф");
    let sources = [(file.clone(), Arc::new(SourceExcerpt::new("fn main() {}")))].into();
    CanvasContent::new(Arc::new(graph), sources, BTreeSet::new())
}

fn file_bounds(view: &CanvasView, node: &NodeId) -> CanvasRect {
    view.snapshot()
        .expect("кадр")
        .nodes()
        .iter()
        .find(|item| item.id() == node)
        .expect("файл")
        .bounds()
}

fn check_fit((window_width, canvas_width): (f32, f32), expected_width: f32, action: Action) {
    let file = super::file("main.rs");
    let content = file_content(&file);
    let node = NodeId::File(file.clone());
    let mut cx = HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(Assets));
    let (handle, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        let bounds = Bounds::new(
            gpui_kit::Point::default(),
            size(px(window_width), px(768.0)),
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            show: false,
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            let canvas = cx.new(|cx| {
                let canvas = CanvasView::new(window, cx);
                match action {
                    Action::StandaloneReveal => canvas,
                    Action::Reveal
                    | Action::FocusSelection
                    | Action::RevealLocation
                    | Action::DoubleClick => canvas.with_workspace_file_fit(window),
                }
            });
            cx.new(|_| Workspace {
                canvas,
                width: canvas_width,
            })
        })
        .expect("окно с холстом")
    });
    cx.update_window(handle, |_, window, cx| {
        let canvas = workspace.read(cx).canvas.clone();
        canvas.update(cx, |view, cx| view.set_content(content, cx));
        window.render_frame(cx);

        // Act: переходим к файлу через обычный обработчик холста.
        if matches!(action, Action::DoubleClick) {
            let center = file_bounds(canvas.read(cx), &node).center();
            let position = point(px(center.x()), px(center.y()));
            window.dispatch_event(
                MouseMoveEvent {
                    position,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            window.dispatch_event(
                MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 2,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        } else if matches!(action, Action::FocusSelection) {
            canvas.update(cx, |view, cx| {
                view.update_selection(|selection| selection.replace_file(file.clone()), cx);
                view.focus_selection(cx);
            });
            assert_eq!(
                canvas.read(cx).state().selection().selected_files().next(),
                Some(&file)
            );
        } else if matches!(action, Action::RevealLocation) {
            let range = TextRange::new(ByteOffset::new(3), ByteOffset::new(7)).expect("main");
            let location = Location::new(file, range);
            canvas.update(cx, |view, cx| view.reveal_location(&location, cx));
            assert!(canvas.read(cx).has_navigation_highlight());
        } else {
            canvas.update(cx, |view, cx| view.reveal(&node, cx));
        }
        window.render_frame(cx);

        // Assert: свободное место остаётся поровну с обеих сторон карточки.
        let bounds = file_bounds(canvas.read(cx), &node);
        assert!((bounds.width() - expected_width).abs() < 0.01, "{bounds:?}");
        assert!(
            canvas_width.mul_add(-0.5, bounds.center().x()).abs() < 0.01,
            "{bounds:?}"
        );
        let center_y = if matches!(action, Action::RevealLocation) {
            let zoom = canvas.read(cx).state().camera().zoom();
            crate::canvas::card_source::edit_row_center(0).mul_add(zoom, bounds.origin().y())
        } else {
            bounds.center().y()
        };
        assert!((center_y - 384.0).abs() < 0.01, "{bounds:?}");
    })
    .expect("вписывание файла");
}
