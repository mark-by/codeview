use super::{test_alpha as alpha, *};
use crate::CanvasPoint;

#[test]
fn short_stroke_does_not_allocate_a_full_viewport() {
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(256.), px(256.)));
    let grid = Grid::new(bounds, 1.).expect("область растеризации");
    let edge = crate::canvas::edge::tests::edge(
        [CanvasPoint::new(10., 20.5), CanvasPoint::new(90., 20.5)],
        1.,
    );

    let tiles = grid.draw(&[PaintRoute::canonical(&edge)], 1.);

    assert!(alpha(&tiles, 50, 20) > 0);
    let pixels: usize = tiles.iter().map(|tile| tile.alpha.len()).sum();
    assert!(pixels <= 256 * 256 / 2, "выделено {pixels} пикселей");
}

#[test]
fn subthreshold_alpha_accumulates_before_quantization() {
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(160.), px(50.)));
    let grid = Grid::new(bounds, 1.).expect("raster viewport");
    let mut edge = crate::canvas::edge::tests::edge(
        [CanvasPoint::new(10., 20.5), CanvasPoint::new(130., 20.5)],
        1.,
    );
    let coverage = crate::canvas::edge_geometry::crowd::MIN_COVERAGE * 0.9;
    edge.geometry = crate::canvas::edge_geometry::EdgePathGeometry::new(
        edge.geometry.endpoints(),
        1.,
        [coverage; 5],
    );
    let routes: Vec<_> = (0..16).map(|_| PaintRoute::canonical(&edge)).collect();
    let tiles = grid.draw(&routes, 1.);
    let expected = 1. - (1. - coverage).powi(16);
    let actual = f32::from(alpha(&tiles, 80, 20)) / 255.;
    assert!((actual - expected).abs() <= 1. / 255.);
}

#[test]
fn middle_fade_draws_both_tails_but_selected_stroke_crosses_center() {
    let bounds = Bounds::new(point(px(10.), px(0.)), size(px(720.), px(40.)));
    let grid = Grid::new(bounds, 2.).expect("raster viewport");
    let edge = crate::canvas::edge::tests::edge(
        [CanvasPoint::new(0., 20.), CanvasPoint::new(7000., 20.)],
        0.1,
    );
    let ordinary = grid.draw(&[PaintRoute::canonical(&edge)], 1.);
    assert!(alpha(&ordinary, 2, 3) > 200 && alpha(&ordinary, 1398, 3) > 200);
    assert_eq!(alpha(&ordinary, 700, 3), 0);
    let mut previous = 255;
    let mut levels = std::collections::BTreeSet::new();
    for x in 2..700 {
        let value = alpha(&ordinary, x, 3);
        assert!(value <= previous + u8::from(previous < 255), "x={x}");
        levels.insert(value);
        previous = value;
    }
    assert!(levels.len() > 12, "ступени вместо плавного профиля");
    let selected = crate::canvas::edge_geometry::tests::focused_long_edge();
    let solid = grid.draw(&[PaintRoute::canonical(&selected)], 1.);
    assert!(alpha(&solid, 2, 3) > 200);
    assert!(alpha(&solid, 700, 3) > 200);
    assert!(alpha(&solid, 1398, 3) > 200);
}

#[test]
fn disabled_highlight_restores_middle_fade_for_selected_route() {
    let bounds = Bounds::new(point(px(10.), px(0.)), size(px(720.), px(40.)));
    let grid = Grid::new(bounds, 2.).expect("raster viewport");
    let mut display = crate::DisplayFilters::default();
    display.set_highlight_selected_connections(false);
    let selected = crate::canvas::edge_geometry::tests::focused_long_edge_with_display(&display);

    let ordinary = grid.draw(&[PaintRoute::canonical(&selected)], 1.);

    assert!(alpha(&ordinary, 2, 3) > 200 && alpha(&ordinary, 1398, 3) > 200);
    assert_eq!(alpha(&ordinary, 700, 3), 0);
}

#[test]
#[cfg(target_os = "macos")]
fn alpha_is_composited_per_route_in_the_image_under_cards() {
    use gpui_kit::*;

    struct Crossing;
    impl Render for Crossing {
        fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
            canvas(
                |bounds, window, _| {
                    let grid = Grid::new(bounds, window.scale_factor()).expect("raster viewport");
                    let mut bins = grid.bins();
                    let p = |x, y| Vertex::new(CanvasPoint::new(x, y), 0.);
                    let ink = Ink {
                        coverage: [1.; 5],
                        fade: None,
                        opacity: 0.5,
                        transpose: false,
                    };
                    let horizontal = [p(4., 23.), p(4., 29.), p(60., 29.), p(60., 23.)];
                    let vertical = [p(24., 4.), p(24., 60.), p(32., 60.), p(32., 4.)];
                    grid.bin(&mut bins, (&horizontal, 0, ink));
                    grid.bin(&mut bins, (&vertical, 1, ink));
                    (
                        grid,
                        bins.into_iter()
                            .filter_map(Tile::raster)
                            .collect::<Vec<_>>(),
                    )
                },
                |bounds, (grid, tiles), window, _| {
                    window.paint_quad(fill(bounds, rgb(0x0020_40a0)));
                    let images = paint((grid, tiles), rgb(0x00d0_2050).into(), window);
                    assert_eq!(images.len(), 1);
                    let image = images.first().expect("uploaded tile");
                    let scale = grid.width / 64;
                    assert_eq!(
                        image
                            .as_bytes(0)
                            .expect("BGRA buffer")
                            .get((26 * scale * grid.width + 12 * scale) * 4 + 3),
                        Some(&128)
                    );
                    let card = Bounds::new(point(px(30.), px(18.)), size(px(10.), px(16.)));
                    window.paint_quad(fill(card, rgb(0x0016_9348)));
                },
            )
            .size_full()
        }
    }

    let mut cx = HeadlessAppContext::with_platform(
        Arc::new(NoopTextSystem),
        Arc::new(()),
        platform::current_headless_renderer,
    );
    let window = cx
        .open_window(size(px(64.), px(64.)), |_, cx| cx.new(|_| Crossing))
        .expect("offscreen canvas");
    cx.simulate_window_scale_factor_change(window.into(), 1.);
    cx.update_window(window.into(), |_, window, _| window.refresh())
        .expect("scale");
    for scale in [1_u16, 2] {
        cx.simulate_window_scale_factor_change(window.into(), f32::from(scale));
        let scale = u32::from(scale);
        cx.update_window(window.into(), |_, window, _| window.refresh())
            .expect("scale");
        let shot = cx.capture_screenshot(window.into()).expect("Metal RGBA");
        assert_eq!(shot.dimensions(), (64 * scale, 64 * scale));
        let rgb_at = |x, y, expected: [u8; 3]| {
            let pixel = shot.get_pixel(x * scale, y * scale).0;
            assert!(
                pixel.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 2),
                "({x},{y}): {pixel:?}"
            );
        };
        rgb_at(5, 5, [0x20, 0x40, 0xa0]);
        rgb_at(12, 26, [0x78, 0x30, 0x78]);
        rgb_at(27, 26, [0xa4, 0x28, 0x64]);
        rgb_at(31, 26, [0x16, 0x93, 0x48]);
    }
}

#[test]
fn thin_stroke_keeps_ink_at_fractional_phases_on_both_sides_of_tile() {
    for scale in [1., 2.] {
        let grid = Grid::new(
            Bounds::new(point(px(0.), px(0.)), size(px(520.), px(30.))),
            scale,
        )
        .expect("raster viewport");
        let x = 256. / scale;
        for slope in [0., 0.015_f32] {
            for phase in 0..32_u8 {
                let y = 12. + f32::from(phase) / (32. * scale);
                let width = 0.375;
                let polygon = [
                    Vertex::new(CanvasPoint::new(x - 8., y), 0.),
                    Vertex::new(CanvasPoint::new(x - 8., y + width), 0.),
                    Vertex::new(CanvasPoint::new(x + 8., slope.mul_add(16., y + width)), 1.),
                    Vertex::new(CanvasPoint::new(x + 8., slope.mul_add(16., y)), 1.),
                ];
                let ink = Ink {
                    coverage: [1.; 5],
                    fade: None,
                    opacity: 1.,
                    transpose: true,
                };
                let mut bins = grid.bins();
                grid.bin(&mut bins, (&polygon, 0, ink));
                let tiles: Vec<_> = bins.into_iter().filter_map(Tile::raster).collect();
                for column in [255, 256] {
                    let integral: f32 = (0..grid.height)
                        .map(|row| f32::from(alpha(&tiles, column, row)) / 255.)
                        .sum();
                    assert!(
                        width.mul_add(-scale, integral).abs() <= 0.02,
                        "scale={scale} slope={slope} phase={phase} column={column}: {integral}"
                    );
                }
            }
        }
    }
}

#[test]
fn ribbon_has_continuous_coverage_across_segments_and_tile_boundary() {
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(520.), px(16.)));
    let frame = Grid::new(bounds, 1.).expect("raster viewport");
    let polygon = |a, b| {
        [
            Vertex::new(CanvasPoint::new(a, 6.), (a - 248.) / 24.),
            Vertex::new(CanvasPoint::new(a, 10.), (a - 248.) / 24.),
            Vertex::new(CanvasPoint::new(b, 10.), (b - 248.) / 24.),
            Vertex::new(CanvasPoint::new(b, 6.), (b - 248.) / 24.),
        ]
    };
    let ink = Ink {
        coverage: [1., 0.75, 0.5, 0.25, 0.],
        fade: None,
        opacity: 1.,
        transpose: true,
    };
    let mut bins = frame.bins();
    frame.bin(&mut bins, (&polygon(248., 256.), 0, ink));
    frame.bin(&mut bins, (&polygon(256., 272.), 0, ink));
    let tiles: Vec<_> = bins.into_iter().filter_map(Tile::raster).collect();
    assert_eq!(tiles.len(), 2);
    for column in 248_u16..272 {
        let x = usize::from(column);
        let tile = tiles
            .iter()
            .find(|tile| x >= tile.x && x < tile.x + tile.width)
            .expect("ink tile");
        let pixel = tile
            .alpha
            .get((8 - tile.y) * tile.width + x - tile.x)
            .expect("raster sample");
        let expected = 1. - (f32::from(column) + 0.5 - 248.) / 24.;
        assert!(
            (f32::from(*pixel) / 255. - expected).abs() <= 1. / 255.,
            "x={x}: {pixel}"
        );
    }
}
