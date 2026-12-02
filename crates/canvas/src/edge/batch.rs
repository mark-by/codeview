use gpui_kit::{Bounds, Path, Pixels};
use rayon::prelude::*;

use super::{EdgeInk, PaintRoute};

const PARALLEL_ROUTES: usize = 64;
const ROUTES_PER_BATCH: usize = 16;

pub(super) struct PaintBatch {
    paths: Vec<(Path, f32)>,
    #[cfg(test)]
    routes: Vec<std::ops::Range<usize>>,
}

impl PaintBatch {
    pub(super) fn prepare(routes: &[PaintRoute], bounds: Bounds<Pixels>) -> Vec<Self> {
        let batches = if routes.is_empty() {
            Vec::new()
        } else if routes.len() < PARALLEL_ROUTES {
            vec![Self::new(routes, bounds)]
        } else {
            // Сохраняем порядок наложения полупрозрачных рёбер независимо от порядка работы потоков.
            routes
                .par_chunks(ROUTES_PER_BATCH)
                .map(|chunk| Self::new(chunk, bounds))
                .collect()
        };
        #[cfg(test)]
        {
            super::paint_probe::begin();
            for (route, (batch, range)) in routes.iter().zip(
                batches
                    .iter()
                    .flat_map(|batch| batch.routes.iter().map(move |range| (batch, range))),
            ) {
                if let Some(paths) = batch.paths.get(range.clone()) {
                    super::paint_probe::record(route, bounds, paths);
                }
            }
        }
        batches
    }

    fn new(routes: &[PaintRoute], bounds: Bounds<Pixels>) -> Self {
        let mut paths = Vec::new();
        #[cfg(test)]
        let mut route_paths = Vec::with_capacity(routes.len());
        for route in routes {
            #[cfg(test)]
            let start = paths.len();
            EdgeInk::new(route, bounds).append(&mut paths);
            #[cfg(test)]
            route_paths.push(start..paths.len());
        }
        Self {
            paths,
            #[cfg(test)]
            routes: route_paths,
        }
    }

    pub(super) fn into_paths(self) -> Vec<(Path, f32)> {
        self.paths
    }
}
