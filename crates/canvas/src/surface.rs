use gpui_kit::{
    AnyElement, App, Bounds, ContentMask, Context, Element, ElementId, FocusHandle,
    GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, LayoutId, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Overflow, PinchEvent, Pixels,
    Point, ScrollEvent, Size, Style, WeakEntity, Window, point, relative,
};

use crate::canvas::{CanvasPoint, CanvasView, interaction::DragState};

pub(super) struct CanvasSurface {
    content: AnyElement,
    view: WeakEntity<CanvasView>,
    focus: FocusHandle,
    pointer: Option<CanvasPoint>,
}

impl CanvasSurface {
    pub(crate) fn new(
        content: AnyElement,
        canvas: &CanvasView,
        cx: &Context<'_, CanvasView>,
    ) -> Self {
        Self {
            content,
            view: cx.entity().downgrade(),
            focus: canvas.focus_handle.clone(),
            pointer: canvas.pointer,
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
                let viewport = crate::Viewport::new(
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                );
                canvas.resize_viewport(viewport, cx);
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
        if let Some(previous) = self.pointer {
            let position = window.mouse_position();
            if !hitbox.is_hovered(window) || local(position, bounds) != previous {
                let view = self.view.clone();
                let hitbox = hitbox.clone();
                window.defer(cx, move |window, cx| {
                    let point = hitbox
                        .is_hovered_at(window.mouse_position(), window)
                        .then(|| local(window.mouse_position(), bounds));
                    if point != Some(previous)
                        && view
                            .update(cx, |canvas, cx| {
                                if canvas.pointer == Some(previous) {
                                    canvas.hover_pointer((point, window), cx);
                                }
                            })
                            .is_err()
                    {
                        tracing::debug!("владелец canvas завершил работу до обновления наведения");
                    }
                });
            }
        }
        // Пузырьковая фаза идёт в обратном порядке: символ получает click раньше фона.
        register_events(
            (self.view.clone(), self.focus.clone()),
            (bounds, hitbox.clone()),
            window,
        );
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.content.paint(window, cx);
        });
    }
}

fn register_events(
    (view, focus): (WeakEntity<CanvasView>, FocusHandle),
    (bounds, hitbox): (Bounds<Pixels>, Hitbox),
    window: &mut Window,
) {
    window.on_mouse_event({
        let view = view.clone();
        let hitbox = hitbox.clone();
        move |event: &MouseDownEvent, phase, window, cx| {
            let middle_button = event.button == MouseButton::Middle;
            // Средняя кнопка начинает перемещение до обработчиков внутри карточек.
            if phase.capture() != middle_button || !hitbox.is_hovered(window) {
                return;
            }
            focus.focus(window, cx);
            if event.button == MouseButton::Left && window.default_prevented() {
                return;
            }
            let point = local(event.position, bounds);
            if view
                .update(cx, |canvas, cx| {
                    canvas.pointer_down((point, event, window), cx);
                })
                .is_ok()
            {
                cx.stop_propagation();
            }
        }
    });
    register_pointer_motion(view.clone(), (bounds, hitbox.clone()), window);
    register_pointer_end(view.clone(), window);
    register_camera_events(view, (bounds, hitbox), window);
}

fn register_pointer_motion(
    view: WeakEntity<CanvasView>,
    (bounds, hitbox): (Bounds<Pixels>, Hitbox),
    window: &mut Window,
) {
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        let point = local(event.position, bounds);
        let inside = hitbox.is_hovered(window);
        let handled = view.update(cx, |canvas, cx| {
            if phase.capture() {
                // Дочерний элемент может остановить всплытие после смещения мыши.
                if let Some(DragState::Context { start, position }) = canvas.drag
                    && event.position != position
                {
                    canvas.drag = Some(DragState::Pan {
                        last: start,
                        middle_button: false,
                    });
                }
                if event.pressed_button.is_none() || canvas.drag.is_none() {
                    canvas.hover_pointer((inside.then_some(point), window), cx);
                } else {
                    canvas.pointer = inside.then_some(point);
                }
                canvas.drag.is_some_and(DragState::pans_with_middle_button)
                    && canvas.pointer_move((point, event.pressed_button), cx)
            } else {
                canvas.pointer_move((point, event.pressed_button), cx)
            }
        });
        if handled.is_ok_and(|handled| handled) {
            cx.stop_propagation();
        }
    });
}

fn register_pointer_end(view: WeakEntity<CanvasView>, window: &mut Window) {
    window.on_mouse_event({
        let view = view.clone();
        move |_: &MouseExitEvent, phase, window, cx| {
            if phase.capture()
                && view
                    .update(cx, |canvas, cx| canvas.hover_pointer((None, window), cx))
                    .is_err()
            {
                tracing::debug!("владелец canvas завершил работу до выхода указателя");
            }
        }
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        let middle_button = event.button == MouseButton::Middle;
        if phase.capture() != middle_button {
            return;
        }
        if view
            .update(cx, |canvas, cx| canvas.pointer_up((event, window), cx))
            .is_ok_and(|handled| handled)
        {
            cx.stop_propagation();
        }
    });
}

fn register_camera_events(
    view: WeakEntity<CanvasView>,
    (bounds, hitbox): (Bounds<Pixels>, Hitbox),
    window: &mut Window,
) {
    window.on_mouse_event({
        let view = view.clone();
        let hitbox = hitbox.clone();
        move |event: &ScrollEvent, phase, window, cx| {
            if phase.bubble() && hitbox.should_handle_scroll(window) {
                let point = local(event.position, bounds);
                if view
                    .update(cx, |canvas, cx| canvas.scroll((point, event, window), cx))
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
                    canvas.pinch((point, event.delta), cx);
                })
                .is_ok()
            {
                cx.stop_propagation();
            }
        }
    });
}

pub(super) fn local(position: Point<Pixels>, bounds: Bounds<Pixels>) -> CanvasPoint {
    let offset = position.relative_to(&bounds.origin);
    CanvasPoint::new(offset.x.into(), offset.y.into())
}
