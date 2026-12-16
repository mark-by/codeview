use gpui_kit::{Bounds, Modifiers, ScrollDelta, ScrollEvent, point, px, size};

use crate::canvas::{
    Camera, CanvasDelta, CanvasPoint, CanvasRect,
    interaction::{apply_pinch, apply_scroll},
    surface::local,
};

#[test]
fn shift_scroll_preserves_an_already_horizontal_delta() {
    let mut camera = Camera::default();
    assert!(camera.zoom_by(2.0));
    let event = ScrollEvent {
        delta: ScrollDelta::Pixels(point(px(24.0), px(0.0))),
        modifiers: Modifiers {
            shift: true,
            ..Default::default()
        },
        ..Default::default()
    };

    assert!(apply_scroll(
        &mut camera,
        (CanvasPoint::default(), &event),
        (px(16.0), false)
    ));

    assert_eq!(camera.offset(), CanvasDelta::new(24.0, 0.0));
    assert_eq!(camera.zoom().to_bits(), 2.0f32.to_bits());
}

#[test]
fn wheel_and_pinch_zoom_hold_the_point_under_an_inset_pointer_after_pan() {
    let mut camera = Camera::default();
    assert!(camera.zoom_by(2.0));
    let bounds = Bounds::new(point(px(80.0), px(40.0)), size(px(500.0), px(400.0)));
    let position = point(px(240.0), px(140.0));
    let pointer = local(position, bounds);
    let pan = ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(20.0), px(-12.0))),
        ..Default::default()
    };
    assert!(apply_scroll(
        &mut camera,
        (pointer, &pan),
        (px(16.0), false)
    ));
    assert_eq!(camera.offset(), CanvasDelta::new(20.0, -12.0));
    let world = CanvasRect::new(CanvasPoint::new(70.0, 56.0), 0.0, 0.0);
    let wheel = ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0.0, -1.0)),
        ..Default::default()
    };
    assert!(apply_scroll(
        &mut camera,
        (pointer, &wheel),
        (px(16.0), true)
    ));
    assert!((camera.zoom() - 2.347_021_8).abs() < 0.000_1);
    assert_at_anchor(world, &camera);

    assert!(apply_pinch(&mut camera, pointer, 0.25));
    assert!((camera.zoom() - 2.933_777).abs() < 0.000_1);
    assert_at_anchor(world, &camera);
}

fn assert_at_anchor(world: CanvasRect, camera: &Camera) {
    let actual = world.to_screen(camera).origin();
    assert!((actual.x() - 160.0).abs() < 0.001, "{actual:?}");
    assert!((actual.y() - 100.0).abs() < 0.001, "{actual:?}");
}
