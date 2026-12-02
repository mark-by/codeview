//! Растеризует непрерывный штрих в непустые тайлы физических пикселей.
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
        .find(|tile| {
            (tile.x..tile.x + tile.width).contains(&x)
                && (tile.y..tile.y + tile.height).contains(&y)
        })
        .and_then(|tile| tile.alpha.get((y - tile.y) * tile.width + x - tile.x))
        .copied()
        .unwrap_or_default()
}

const TILE: usize = 256;
const MAX_DIMENSION: usize = 16_384;
const MAX_PIXELS: usize = 16 * 1024 * 1024;

pub(super) fn paint(
    grid: Grid,
    tiles: Vec<Tile>,
    color: Hsla,
    window: &mut Window,
) -> Vec<Arc<RenderImage>> {
    let color = Rgba::from(color);
    let byte = |v: f32| (v * 255.).round() as u8;
    let [b, g, r] = [byte(color.b), byte(color.g), byte(color.r)];
    let mut images = Vec::with_capacity(tiles.len());
    for tile in tiles {
        let bounds = grid.bounds(&tile);
        let bytes = tile
            .alpha
            .into_iter()
            .flat_map(|alpha| [b, g, r, alpha])
            .collect();
        let Some(buffer) = image::RgbaImage::from_raw(tile.width as u32, tile.height as u32, bytes)
        else {
            continue;
        };
        let frames: smallvec::SmallVec<[_; 1]> = smallvec::smallvec![image::Frame::new(buffer)];
        let image = Arc::new(RenderImage::new(frames));
        if let Err(error) =
            window.paint_image(bounds, bounds, Corners::default(), image.clone(), 0, false)
        {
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
    fn new(p: CanvasPoint, t: f32) -> Self {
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

fn accumulate_pixel(accum: &mut [f32], touched: &mut Vec<usize>, index: usize, alpha: f32) {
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
        let [a, b, c, d, e] = self.coverage;
        let t = t.clamp(0., 1.) * 4.;
        let (lo, hi, start) = if t < 1. {
            (a, b, 0.)
        } else if t < 2. {
            (b, c, 1.)
        } else if t < 3. {
            (c, d, 2.)
        } else {
            (d, e, 3.)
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
        let width = ((f32::from(bounds.right()) * scale).round() - origin.0) as usize;
        let height = ((f32::from(bounds.bottom()) * scale).round() - origin.1) as usize;
        (width > 0
            && height > 0
            && width <= MAX_DIMENSION
            && height <= MAX_DIMENSION
            && width * height <= MAX_PIXELS)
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
                px((self.origin.0 + tile.x as f32) / self.scale),
                px((self.origin.1 + tile.y as f32) / self.scale),
            ),
            size(
                px(tile.width as f32 / self.scale),
                px(tile.height as f32 / self.scale),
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
            cubic.ribbon(self.scale, g.width(), |t, left, right| {
                let pair = [Vertex::new(left, t), Vertex::new(right, t)];
                if let Some([a, b]) = last {
                    if ink.fade.is_none_or(|fade| fade.intersects(a.t, t)) {
                        self.bin(&mut bins, &[a, b, pair[1], pair[0]], index * 2, ink);
                    }
                }
                last = Some(pair);
            });
            if let Some([a, b]) = g.arrow_wings() {
                let arrow = [
                    Vertex::new(a, 0.),
                    Vertex::new(g.endpoints()[0], 0.),
                    Vertex::new(b, 0.),
                ];
                self.bin(&mut bins, &arrow, index * 2 + 1, Ink { fade: None, ..ink });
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
                    width: (self.width - x).min(TILE),
                    height: (self.height - y).min(TILE),
                    jobs: Vec::new(),
                    alpha: Vec::new(),
                })
            })
            .collect()
    }

    fn bin(self, bins: &mut [Tile], points: &[Vertex], route: usize, ink: Ink) {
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
        for y in region.top / TILE..=(region.bottom - 1) / TILE {
            for x in region.left / TILE..=(region.right - 1) / TILE {
                if let Some(tile) = bins.get_mut(y * columns + x) {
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
            left: l.floor() as usize,
            right: r.ceil() as usize,
            top: t.floor() as usize,
            bottom: b.ceil() as usize,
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
}

impl Tile {
    fn raster(mut self) -> Option<Self> {
        if self.jobs.is_empty() {
            return None;
        }
        let mut composite = vec![0_f32; self.width * self.height];
        let mut accum = vec![0_f32; composite.len()];
        let mut touched = Vec::new();
        for jobs in self.jobs.chunk_by(|a, b| a.route == b.route) {
            for job in jobs {
                self.scan(job, &mut accum, &mut touched);
            }
            for i in touched.drain(..) {
                if let (Some(a), Some(dst)) = (accum.get_mut(i), composite.get_mut(i)) {
                    *dst = (1. - *dst).mul_add((*a).min(1.), *dst);
                    *a = 0.;
                }
            }
        }
        self.jobs = Vec::new();
        self.alpha = composite
            .into_iter()
            .map(|alpha| (255. * alpha).round() as u8)
            .collect();
        self.alpha.iter().any(|&a| a != 0).then_some(self)
    }

    fn scan(&self, job: &Job, accum: &mut [f32], touched: &mut Vec<usize>) {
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
        for y in r.top.max(oy)..r.bottom.min(oy + height) {
            let lo = ymin.max(y as f32);
            let hi = ymax.min(y as f32 + 1.);
            for dy in [0.25, 0.75] {
                let y_sample = (hi - lo).mul_add(dy, lo);
                let Some([left, right]) = row_intersections(&vertices, y_sample) else {
                    continue;
                };
                let dt = (right.1 - left.1) / (right.0 - left.0);
                for x in
                    (left.0.floor() as usize).max(ox)..(right.0.ceil() as usize).min(ox + width)
                {
                    let l = left.0.max(x as f32);
                    let r = right.0.min(x as f32 + 1.);
                    let a = job
                        .ink
                        .alpha(dt.mul_add(f32::midpoint(l, r) - left.0, left.1))
                        * ((r - l) * (hi - lo) * 0.5);
                    if a <= 0. {
                        continue;
                    }
                    let i = if swap {
                        (x - ox) * self.width + y - oy
                    } else {
                        (y - oy) * self.width + x - ox
                    };
                    accumulate_pixel(accum, touched, i, a);
                }
            }
        }
    }
}
