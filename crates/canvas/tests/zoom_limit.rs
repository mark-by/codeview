//! Проверки общего предела масштаба камеры.

use codeview_canvas::{Camera, CanvasDelta, CanvasPoint, CanvasRect, Viewport};

#[test]
fn camera_zoom_stops_at_the_fit_limit_without_moving_the_anchor() {
    let viewport = Viewport::new(1024.0, 768.0);
    let anchor = CanvasPoint::new(512.0, 384.0);
    let world = CanvasRect::new(CanvasPoint::new(80.0, 48.0), 8.0, 8.0);
    let mut fitted = Camera::default();
    assert!(fitted.fit_to(world, viewport));
    let mut camera = Camera::default();
    assert!(camera.pan_by(CanvasDelta::new(
        anchor.x() - world.center().x(),
        anchor.y() - world.center().y(),
    )));

    assert!(camera.zoom_at(anchor, 32.0));

    assert_eq!(camera.zoom().to_bits(), fitted.zoom().to_bits());
    assert_eq!(camera.offset(), fitted.offset());
}

#[test]
fn camera_fit_keeps_the_configured_limit_after_reset() {
    let viewport = Viewport::new(1024.0, 768.0);
    let anchor = CanvasPoint::new(512.0, 384.0);
    let content = CanvasRect::new(CanvasPoint::new(80.0, 48.0), 8.0, 8.0);
    let mut camera = Camera::default();
    let maximum = 24.0_f32;
    assert!(camera.set_maximum_zoom(maximum, anchor));

    camera.fit();
    assert!(camera.fit_to(content, viewport));

    assert_eq!(camera.zoom().to_bits(), maximum.to_bits());
    assert_eq!(camera.offset(), CanvasDelta::new(-1504.0, -864.0));
}

#[test]
fn camera_restoration_caps_a_saved_zoom_without_moving_the_anchor() {
    let anchor = CanvasPoint::new(512.0, 384.0);
    let mut camera = Camera::default();
    let maximum = 4.0_f32;
    assert!(camera.set_maximum_zoom(maximum, anchor));

    let saved = (CanvasDelta::new(-128.0, -16.0), 8.0);
    assert!(camera.restore_pose(saved, anchor));

    assert_eq!(camera.zoom().to_bits(), maximum.to_bits());
    assert_eq!(camera.offset(), CanvasDelta::new(192.0, 184.0));
}
