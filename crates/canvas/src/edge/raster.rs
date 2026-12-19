//! Растеризует непрерывный штрих в непустые тайлы физических пикселей.
use num_traits::AsPrimitive;
use std::sync::Arc;

use gpui_kit::{Bounds, Corners, Hsla, Pixels, RenderImage, Rgba, Window, point, px, size};
use rayon::prelude::*;

use super::{MiddleFade, PaintRoute, curve::Cubic};
use crate::CanvasPoint;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) fn test_alpha(tiles: &[Tile], x: usize, y: usize) -> u8 {
    tiles
        .iter()
        .find_map(|tile| {
            let column = x.checked_sub(tile.x)?;
            let row = y.checked_sub(tile.y)?;
            if column >= tile.width || row >= tile.height {
                return None;
            }
            tile.alpha
                .get(row.checked_mul(tile.width)?.checked_add(column)?)
        })
        .copied()
        .unwrap_or_default()
}

const TILE: usize = 256;
const MAX_DIMENSION: usize = 16_384;
const MAX_PIXELS: usize = 16 * 1024 * 1024;

pub(super) fn paint(
    (grid, tiles): (Grid, Vec<Tile>),
    color: Hsla,
    window: &mut Window,
) -> Vec<Arc<RenderImage>> {
    let color = Rgba::from(color);
    let byte = |v: f32| AsPrimitive::<u8>::as_((v * 255.).round());
    let [b, g, r] = [byte(color.b), byte(color.g), byte(color.r)];
    let mut images = Vec::with_capacity(tiles.len());
    for tile in tiles {
        let bounds = grid.bounds(&tile);
        let bytes = tile
            .alpha
            .into_iter()
            .flat_map(|alpha| [b, g, r, alpha])
            .collect();
        let Some(buffer) = image::RgbaImage::from_raw(
            AsPrimitive::<u32>::as_(tile.width),
            AsPrimitive::<u32>::as_(tile.height),
            bytes,
        ) else {
            continue;
        };
        let frames: smallvec::SmallVec<[_; 1]> = smallvec::smallvec![image::Frame::new(buffer)];
        let image = Arc::new(RenderImage::new(frames));
        if let Err(error) = window.paint_image(
            bounds,
            bounds,
            Corners::default(),
            Arc::clone(&image),
            0,
            false,
        ) {
            tracing::warn!(%error, "не удалось загрузить тайл связей");
        }
        images.push(image);
    }
    images
}

#[derive(Clone, Copy)]
struct Vertex {
    x: f32,
    y: f32,
    t: f32,
}

impl Vertex {
    const fn new(p: CanvasPoint, t: f32) -> Self {
        Self {
            x: p.x(),
            y: p.y(),
            t,
        }
    }

    fn at_y(self, other: Self, y: f32) -> Option<(f32, f32)> {
        if y < self.y.min(other.y) || y >= self.y.max(other.y) {
            return None;
        }
        let u = (y - self.y) / (other.y - self.y);
        Some((
            (other.x - self.x).mul_add(u, self.x),
            (other.t - self.t).mul_add(u, self.t),
        ))
    }
}

fn row_intersections(vertices: &[Vertex], y: f32) -> Option<[(f32, f32); 2]> {
    let (mut left, mut right) = ((f32::INFINITY, 0.), (f32::NEG_INFINITY, 0.));
    for (a, b) in vertices.iter().zip(vertices.iter().cycle().skip(1)) {
        if let Some(p) = a.at_y(*b, y) {
            if p.0 < left.0 {
                left = p;
            }
            if p.0 > right.0 {
                right = p;
            }
        }
    }
    (right.0 > left.0).then_some([left, right])
}

fn accumulate_pixel((accum, touched): (&mut [f32], &mut Vec<usize>), index: usize, alpha: f32) {
    if let Some(sum) = accum.get_mut(index) {
        if *sum == 0. {
            touched.push(index);
        }
        *sum += alpha;
    }
}

#[derive(Clone, Copy)]
struct Ink {
    coverage: [f32; 5],
    fade: Option<MiddleFade>,
    opacity: f32,
    transpose: bool,
}

impl Ink {
    fn alpha(self, t: f32) -> f32 {
        let [first, quarter, middle, three_quarters, last] = self.coverage;
        let t = t.clamp(0., 1.) * 4.;
        let (lo, hi, start) = if t < 1. {
            (first, quarter, 0.)
        } else if t < 2. {
            (quarter, middle, 1.)
        } else if t < 3. {
            (middle, three_quarters, 2.)
        } else {
            (three_quarters, last, 3.)
        };
        let coverage = (hi - lo).mul_add(t - start, lo);
        self.opacity * coverage * self.fade.map_or(1., |fade| fade.alpha(t * 0.25))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Grid {
    width: usize,
    height: usize,
    scale: f32,
    origin: (f32, f32),
}

impl Grid {
    pub(super) fn new(bounds: Bounds<Pixels>, scale: f32) -> Option<Self> {
        let origin = (
            (f32::from(bounds.left()) * scale).round(),
            (f32::from(bounds.top()) * scale).round(),
        );
        let width =
            AsPrimitive::<usize>::as_((f32::from(bounds.right()) * scale).round() - origin.0);
        let height =
            AsPrimitive::<usize>::as_((f32::from(bounds.bottom()) * scale).round() - origin.1);
        (width > 0
            && height > 0
            && width <= MAX_DIMENSION
            && height <= MAX_DIMENSION
            && width.checked_mul(height)? <= MAX_PIXELS)
            .then_some(Self {
                width,
                height,
                scale,
                origin,
            })
    }

    pub(super) fn bounds(self, tile: &Tile) -> Bounds<Pixels> {
        Bounds::new(
            point(
                px((self.origin.0 + AsPrimitive::<f32>::as_(tile.x)) / self.scale),
                px((self.origin.1 + AsPrimitive::<f32>::as_(tile.y)) / self.scale),
            ),
            size(
                px(AsPrimitive::<f32>::as_(tile.width) / self.scale),
                px(AsPrimitive::<f32>::as_(tile.height) / self.scale),
            ),
        )
    }

    pub(super) fn draw(self, routes: &[PaintRoute], base_alpha: f32) -> Vec<Tile> {
        if routes.is_empty() {
            return Vec::new();
        }
        let mut bins = self.bins();
        for (index, route) in routes.iter().enumerate() {
            let g = &route.geometry;
            let [from, to] = g.endpoints();
            let ink = Ink {
                coverage: g.coverage(),
                fade: (!g.is_file_focused())
                    .then(|| MiddleFade::for_layout_endpoints(route.endpoints))
                    .flatten(),
                opacity: route.opacity * base_alpha,
                transpose: (to.x() - from.x()).abs() >= (to.y() - from.y()).abs(),
            };
            if ink.coverage.iter().all(|&a| a <= 0.) || ink.opacity <= 0. {
                continue;
            }
            let cubic = Cubic::from_geometry(g);
            let mut last: Option<[Vertex; 2]> = None;
            cubic.ribbon((self.scale, g.width()), |t, left, right| {
                let pair = [Vertex::new(left, t), Vertex::new(right, t)];
                if let Some([a, b]) = last
                    && ink.fade.is_none_or(|fade| fade.intersects(a.t, t))
                {
                    self.bin(
                        &mut bins,
                        (&[a, b, pair[1], pair[0]], index.saturating_mul(2), ink),
                    );
                }
                last = Some(pair);
            });
            if let Some([a, b]) = g.arrow_wings() {
                let arrow = [
                    Vertex::new(a, 0.),
                    Vertex::new(g.endpoints()[0], 0.),
                    Vertex::new(b, 0.),
                ];
                self.bin(
                    &mut bins,
                    (
                        &arrow,
                        index.saturating_mul(2).saturating_add(1),
                        Ink { fade: None, ..ink },
                    ),
                );
            }
        }
        bins.into_par_iter().filter_map(Tile::raster).collect()
    }

    fn bins(self) -> Vec<Tile> {
        (0..self.height)
            .step_by(TILE)
            .flat_map(|y| {
                (0..self.width).step_by(TILE).map(move |x| Tile {
                    x,
                    y,
                    width: self.width.saturating_sub(x).min(TILE),
                    height: self.height.saturating_sub(y).min(TILE),
                    ink_bounds: Region::EMPTY,
                    jobs: Vec::new(),
                    alpha: Vec::new(),
                })
            })
            .collect()
    }

    fn bin(self, bins: &mut [Tile], (points, route, ink): (&[Vertex], usize, Ink)) {
        let mut vertices = smallvec::SmallVec::<[Vertex; 4]>::new();
        vertices.extend(points.iter().map(|p| Vertex {
            x: p.x * self.scale,
            y: p.y * self.scale,
            ..*p
        }));
        let mut region = Region::from_points(&vertices);
        region.right = region.right.min(self.width);
        region.bottom = region.bottom.min(self.height);
        if region.left >= region.right || region.top >= region.bottom {
            return;
        }
        let columns = self.width.div_ceil(TILE);
        let job = Job {
            vertices,
            route,
            ink,
        };
        for y in region.top / TILE..=region.bottom.saturating_sub(1) / TILE {
            for x in region.left / TILE..=region.right.saturating_sub(1) / TILE {
                if let Some(tile) = bins.get_mut(y.saturating_mul(columns).saturating_add(x)) {
                    tile.ink_bounds.include(&region);
                    tile.jobs.push(job.clone());
                }
            }
        }
    }
}

struct Region {
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
}

impl Region {
    const EMPTY: Self = Self {
        left: usize::MAX,
        top: usize::MAX,
        right: 0,
        bottom: 0,
    };

    fn include(&mut self, other: &Self) {
        self.left = self.left.min(other.left);
        self.top = self.top.min(other.top);
        self.right = self.right.max(other.right);
        self.bottom = self.bottom.max(other.bottom);
    }

    fn from_points(points: &[Vertex]) -> Self {
        let (mut l, mut r, mut t, mut b) = (
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
        );
        for p in points {
            l = l.min(p.x);
            r = r.max(p.x);
            t = t.min(p.y);
            b = b.max(p.y);
        }
        Self {
            left: AsPrimitive::<usize>::as_(l.floor()),
            right: AsPrimitive::<usize>::as_(r.ceil()),
            top: AsPrimitive::<usize>::as_(t.floor()),
            bottom: AsPrimitive::<usize>::as_(b.ceil()),
        }
    }
}

#[derive(Clone)]
struct Job {
    vertices: smallvec::SmallVec<[Vertex; 4]>,
    route: usize,
    ink: Ink,
}

pub(super) struct Tile {
    pub(super) x: usize,
    pub(super) y: usize,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) alpha: Vec<u8>,
    jobs: Vec<Job>,
    ink_bounds: Region,
}

impl Tile {
    // Округляем наружу до блоков по 16 пикселей (64 байта BGRA в строке).
    // Координаты вершин остаются абсолютными, поэтому выборки на стыках не меняются.
    fn trim(&mut self) {
        const BLOCK: usize = 16;
        let ink = &self.ink_bounds;
        let right = self
            .x
            .saturating_add(self.width)
            .min(ink.right.next_multiple_of(BLOCK));
        let bottom = self
            .y
            .saturating_add(self.height)
            .min(ink.bottom.next_multiple_of(BLOCK));
        self.x = self.x.max(ink.left.saturating_sub(ink.left % BLOCK));
        self.y = self.y.max(ink.top.saturating_sub(ink.top % BLOCK));
        self.width = right.saturating_sub(self.x);
        self.height = bottom.saturating_sub(self.y);
    }

    fn raster(mut self) -> Option<Self> {
        if self.jobs.is_empty() {
            return None;
        }
        self.trim();
        let mut composite = vec![0_f32; self.width.checked_mul(self.height)?];
        let mut accum = vec![0_f32; composite.len()];
        let mut touched = Vec::new();
        for jobs in self.jobs.chunk_by(|a, b| a.route == b.route) {
            for job in jobs {
                self.scan(job, (&mut accum, &mut touched));
            }
            for &i in &touched {
                if let (Some(a), Some(dst)) = (accum.get_mut(i), composite.get_mut(i)) {
                    *dst = (1. - *dst).mul_add((*a).min(1.), *dst);
                    *a = 0.;
                }
            }
            touched.clear();
        }
        self.jobs = Vec::new();
        self.alpha = composite
            .into_iter()
            .map(|alpha| AsPrimitive::<u8>::as_((255. * alpha).round()))
            .collect();
        self.alpha.iter().any(|&a| a != 0).then_some(self)
    }

    fn scan(&self, job: &Job, (accum, touched): (&mut [f32], &mut Vec<usize>)) {
        let swap = job.ink.transpose;
        let mut vertices = job.vertices.clone();
        let (ox, oy, width, height) = if swap {
            for v in &mut vertices {
                std::mem::swap(&mut v.x, &mut v.y);
            }
            (self.y, self.x, self.height, self.width)
        } else {
            (self.x, self.y, self.width, self.height)
        };
        let r = Region::from_points(&vertices);
        let ymin = vertices.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
        let ymax = vertices
            .iter()
            .map(|p| p.y)
            .fold(f32::NEG_INFINITY, f32::max);
        for y in r.top.max(oy)..r.bottom.min(oy.saturating_add(height)) {
            let lo = ymin.max(AsPrimitive::<f32>::as_(y));
            let hi = ymax.min(AsPrimitive::<f32>::as_(y) + 1.);
            for dy in [0.25, 0.75] {
                let y_sample = (hi - lo).mul_add(dy, lo);
                let Some([left, right]) = row_intersections(&vertices, y_sample) else {
                    continue;
                };
                let dt = (right.1 - left.1) / (right.0 - left.0);
                for x in AsPrimitive::<usize>::as_(left.0.floor()).max(ox)
                    ..AsPrimitive::<usize>::as_(right.0.ceil()).min(ox.saturating_add(width))
                {
                    let l = left.0.max(AsPrimitive::<f32>::as_(x));
                    let r = right.0.min(AsPrimitive::<f32>::as_(x) + 1.);
                    let a = job
                        .ink
                        .alpha(dt.mul_add(f32::midpoint(l, r) - left.0, left.1))
                        * ((r - l) * (hi - lo) * 0.5);
                    if a <= 0. {
                        continue;
                    }
                    let dx = x.saturating_sub(ox);
                    let dy = y.saturating_sub(oy);
                    let (row, column) = if swap { (dx, dy) } else { (dy, dx) };
                    let i = row.saturating_mul(self.width).saturating_add(column);
                    accumulate_pixel((accum, touched), i, a);
                }
            }
        }
    }
}
