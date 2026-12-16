use std::cell::RefCell;

use gpui_kit::{
    Bounds, ContentMask, PaintedPath, Path, PathCurve, PathTile, Pixels, ScaledPixels, black,
};

use crate::CanvasPoint;

use super::PaintRoute;

thread_local! {
    static FRAME: RefCell<Option<Vec<PaintedRoute>>> = const { RefCell::new(None) };
    static RASTER: RefCell<Vec<(usize, usize, Vec<u8>)>> = const { RefCell::new(Vec::new()) };
}

#[derive(Debug, PartialEq)]
pub(in crate::canvas) struct PaintedRoute {
    pub(crate) id: usize,
    pub(crate) endpoints: [CanvasPoint; 2],
    pub(crate) opacity: f32,
    paths: Vec<PaintedInk>,
}

#[derive(Debug, PartialEq)]
struct PaintedInk {
    bounds: Bounds<ScaledPixels>,
    alpha: f32,
    curves: Vec<PathCurve>,
    tiles: Vec<PathTile>,
}

pub(in crate::canvas) fn enable() {
    FRAME.with(|frame| *frame.borrow_mut() = Some(Vec::new()));
}

pub(in crate::canvas) fn take() -> Vec<PaintedRoute> {
    FRAME.with(|frame| std::mem::take(frame.borrow_mut().as_mut().expect("paint probe enabled")))
}

pub(in crate::canvas) fn take_raster() -> Vec<(usize, usize, Vec<u8>)> {
    RASTER.with(|raster| std::mem::take(&mut *raster.borrow_mut()))
}

pub(super) fn begin() {
    RASTER.with(|raster| raster.borrow_mut().clear());
    FRAME.with(|frame| {
        if let Some(frame) = frame.borrow_mut().as_mut() {
            frame.clear();
        }
    });
}

pub(super) fn record_raster(routes: &[PaintRoute], tiles: &[super::raster::Tile]) {
    begin();
    FRAME.with(|frame| {
        if let Some(frame) = frame.borrow_mut().as_mut() {
            RASTER.with(|raster| {
                raster.borrow_mut().extend(
                    tiles
                        .iter()
                        .map(|tile| (tile.x, tile.y, tile.alpha.clone())),
                );
            });
            if tiles.is_empty() {
                return;
            }
            frame.extend(routes.iter().map(|route| PaintedRoute {
                id: route.id,
                endpoints: route.geometry.endpoints(),
                opacity: route.opacity,
                paths: Vec::new(),
            }));
        }
    });
}

pub(super) fn record(route: &PaintRoute, bounds: Bounds<Pixels>, paths: &[(Path, f32)]) {
    FRAME.with(|frame| {
        let mut frame = frame.borrow_mut();
        let Some(frame) = frame.as_mut() else { return };
        let paths: Vec<_> = paths
            .iter()
            .filter_map(|(path, alpha)| {
                let mut info = Vec::new();
                let mut curves = Vec::new();
                let mut tiles = Vec::new();
                PaintedPath::new(
                    path.clone(),
                    1.0,
                    ContentMask { bounds },
                    black().opacity(*alpha).into(),
                )
                .append_to(&mut info, &mut curves, &mut tiles);
                let bounds = info.first()?.bounds;
                (!tiles.is_empty()).then_some(PaintedInk {
                    bounds,
                    alpha: *alpha,
                    curves,
                    tiles,
                })
            })
            .collect();
        if !paths.is_empty() {
            frame.push(PaintedRoute {
                id: route.id,
                endpoints: route.geometry.endpoints(),
                opacity: route.opacity,
                paths,
            });
        }
    });
}
