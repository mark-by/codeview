use gpui_kit::*;

use crate::{CanvasPoint, CanvasView};

pub(crate) struct CanvasSurface {
    content: AnyElement,
    view: WeakEntity<CanvasView>,
    focus: FocusHandle,
}

impl CanvasSurface {
    pub(crate) fn new(
        content: AnyElement,
        view: WeakEntity<CanvasView>,
        focus: FocusHandle,
    ) -> Self {
        Self {
            content,
            view,
            focus,
        }
    }
}

impl Element for CanvasSurface {
    type RequestLayoutState = LayoutId;
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("canvas-surface".into()))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let child = self.content.request_layout(window, cx);
        let style = Style {
            size: Size {
                width: relative(1.0).into(),
                height: relative(1.0).into(),
            },
            overflow: point(Overflow::Hidden, Overflow::Hidden),
            ..Style::default()
        };
        (window.request_layout(style, vec![child], cx), child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.content.prepaint(window, cx);
        });
        if self
            .view
            .update(cx, |canvas, cx| {
                canvas.resize_viewport(
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                    cx,
                );
            })
            .is_err()
        {
            tracing::warn!("владелец canvas завершил работу во время измерения viewport");
        }
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Пузырьковая фаза идёт в обратном порядке: символ получает click раньше фона.
        register_events(
            self.view.clone(),
            self.focus.clone(),
            bounds,
            hitbox.clone(),
            window,
        );
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.content.paint(window, cx);
        });
    }
}

fn register_events(
    view: WeakEntity<CanvasView>,
    focus: FocusHandle,
    bounds: Bounds<Pixels>,
    hitbox: Hitbox,
    window: &mut Window,
) {
    window.on_mouse_event({
        let view = view.clone();
        let hitbox = hitbox.clone();
        move |event: &MouseDownEvent, phase, window, cx| {
            if !phase.bubble() || !hitbox.is_hovered(window) {
                return;
            }
            focus.focus(window, cx);
            if event.button == MouseButton::Left && window.default_prevented() {
                return;
            }
            let point = local(event.position, bounds);
            if view
                .update(cx, |canvas, cx| {
                    canvas.pointer_down(point, event, cx);
                })
                .is_ok()
            {
                cx.stop_propagation();
            }
        }
    });
    window.on_mouse_event({
        let view = view.clone();
        move |event: &MouseMoveEvent, phase, _, cx| {
            if !phase.bubble() {
                return;
            }
            let point = local(event.position, bounds);
            let handled = view.update(cx, |canvas, cx| {
                canvas.pointer_move(point, event.pressed_button, cx)
            });
            if handled.is_ok_and(|handled| handled) {
                cx.stop_propagation();
            }
        }
    });
    window.on_mouse_event({
        let view = view.clone();
        move |event: &MouseUpEvent, phase, _, cx| {
            if !phase.bubble() {
                return;
            }
            if view
                .update(cx, |canvas, cx| canvas.pointer_up(event.button, cx))
                .is_ok_and(|handled| handled)
            {
                cx.stop_propagation();
            }
        }
    });
    window.on_mouse_event({
        let view = view.clone();
        let hitbox = hitbox.clone();
        move |event: &ScrollEvent, phase, window, cx| {
            if phase.bubble() && hitbox.is_hovered(window) {
                let point = local(event.position, bounds);
                if view
                    .update(cx, |canvas, cx| canvas.scroll(point, event, window, cx))
                    .is_ok()
                {
                    cx.stop_propagation();
                }
            }
        }
    });
    window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
        if phase.bubble() && hitbox.is_hovered(window) {
            let point = local(event.position, bounds);
            if view
                .update(cx, |canvas, cx| {
                    canvas.pinch(point, event.delta, cx);
                })
                .is_ok()
            {
                cx.stop_propagation();
            }
        }
    });
}

pub(crate) fn local(position: Point<Pixels>, bounds: Bounds<Pixels>) -> CanvasPoint {
    CanvasPoint::new(
        f32::from(position.x - bounds.left()),
        f32::from(position.y - bounds.top()),
    )
}
