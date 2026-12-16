use std::collections::{BTreeMap, HashMap};

use crate::CanvasPoint;

const SPREAD: f64 = 2.0;
const STUB: f64 = 8.0;
const MAX_EDGES: usize = 200_000;
const ATTEMPTS: i64 = 64;

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
}

struct Candidate {
    input: usize,
    axis: Axis,
    center: f64,
    limits: [f64; 2],
    interval: [f64; 2],
}

impl Candidate {
    fn new(input: usize, [start, end]: [CanvasPoint; 2]) -> Option<Self> {
        let [x0, x1] = [f64::from(start.x()), f64::from(end.x())];
        let [y0, y1] = [f64::from(start.y()), f64::from(end.y())];
        let vertical_span = [y0.min(y1), y0.max(y1)];
        if vertical_span[0] >= vertical_span[1] {
            return None;
        }
        let candidate = if x1 - x0 >= 2.0 * STUB {
            Self {
                input,
                axis: Axis::X,
                center: f64::midpoint(x0, x1),
                limits: [x0 + STUB, x1 - STUB],
                interval: vertical_span,
            }
        } else {
            Self {
                input,
                axis: Axis::Y,
                center: f64::midpoint(y0, y1),
                limits: [f64::NEG_INFINITY, f64::INFINITY],
                interval: [x0.min(x1) - STUB, x0.max(x1) + STUB],
            }
        };
        Some(candidate)
    }

    fn length(&self) -> f64 {
        let [lo, hi] = self.interval;
        hi - lo
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "Байткод квантует полосы и интервалы в i64, а итоговое смещение — в f32"
    )]
    fn reserve(&self, lanes: &mut HashMap<i64, BTreeMap<i64, i64>>) -> f32 {
        let origin = (self.center / SPREAD).round() as i64;
        let [lo, hi] = self.interval;
        let left = ((lo - SPREAD) * 4.0).floor() as i64;
        let right = ((hi + SPREAD) * 4.0).ceil() as i64;
        let [first, last] = self.limits;
        for attempt in 0..ATTEMPTS {
            let distance = attempt.saturating_add(1) / 2;
            let lane = origin.wrapping_add(if attempt % 2 == 0 {
                distance.saturating_neg()
            } else {
                distance
            });
            let coord = lane as f64 * SPREAD;
            if coord >= first
                && coord <= last
                && reserve(lanes.entry(lane).or_default(), left, right)
            {
                return (coord - self.center) as f32;
            }
        }
        0.0
    }
}

fn reserve(intervals: &mut BTreeMap<i64, i64>, left: i64, right: i64) -> bool {
    if intervals
        .range(..left)
        .next_back()
        .is_some_and(|(_, &end)| end > left)
        || intervals.range(left..right).next().is_some()
    {
        return false;
    }
    intervals.insert(left, right);
    true
}

pub(super) fn offsets(endpoints: impl ExactSizeIterator<Item = [CanvasPoint; 2]>) -> Vec<f32> {
    let mut offsets = vec![0.0; endpoints.len()];
    if endpoints.len() > MAX_EDGES {
        return offsets;
    }
    let mut candidates: Vec<_> = endpoints
        .enumerate()
        .filter_map(|(i, ends)| Candidate::new(i, ends))
        .collect();
    candidates.sort_by(|a, b| a.length().total_cmp(&b.length()));
    let (mut horizontal, mut vertical) = (HashMap::new(), HashMap::new());
    for candidate in candidates {
        let lanes = match candidate.axis {
            Axis::X => &mut vertical,
            Axis::Y => &mut horizontal,
        };
        if let Some(offset) = offsets.get_mut(candidate.input) {
            *offset = candidate.reserve(lanes);
        }
    }
    offsets
}

#[cfg(test)]
mod tests;
