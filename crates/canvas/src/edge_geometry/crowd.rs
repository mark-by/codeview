//! Метки плотности привязаны к мировой сетке, а не к положению viewport.

use super::EdgeGeometry;
use crate::canvas::{CanvasPoint, card_source::edit_detail_zoom};

const QUOTA: usize = 2;
const GRID_SCALE: f32 = 16.0;
const CELL_PX: f32 = 20.0;
const FADE_END: f32 = 5.0;
const RECOVERY_START: [f32; 5] = [0.125, 0.10, 0.08, 0.065, 0.05];
pub(in crate::canvas) const MIN_COVERAGE: f32 = 0.002;

pub(in crate::canvas) type Levels = [u8; 5];

pub(in crate::canvas) struct CrowdCoverage {
    density: [f32; 34],
    recovery: [f32; RECOVERY_START.len()],
}

impl CrowdCoverage {
    pub(crate) fn new(zoom: f32) -> Self {
        let mut density = [1.0; 34];
        if zoom < edit_detail_zoom() {
            let mut cell = zoom / GRID_SCALE;
            for value in density.iter_mut().skip(1) {
                *value = smoothstep(CELL_PX, FADE_END * CELL_PX, cell);
                cell *= 2.0;
            }
        }
        // Даже совпадающие маршруты полностью видны на масштабе чтения кода.
        // Начиная этот переход раньше для сильных пар, растягиваем их затухание.
        let recovery = RECOVERY_START.map(|start| smoothstep(start, edit_detail_zoom(), zoom));
        Self { density, recovery }
    }

    pub(crate) fn for_edge(&self, levels: Levels, pair_count: usize) -> Option<[f32; 5]> {
        let tier = pair_count.max(1).ilog2() as usize;
        let recovery = self
            .recovery
            .get(tier)
            .or_else(|| self.recovery.last())
            .copied()
            .unwrap_or_default();
        let coverage = levels.map(|level| {
            self.density
                .get(usize::from(level))
                .copied()
                .unwrap_or(1.0)
                .max(recovery)
        });
        coverage
            .iter()
            .any(|&value| value >= MIN_COVERAGE)
            .then_some(coverage)
    }
}

fn smoothstep(start: f32, end: f32, value: f32) -> f32 {
    let t = ((value - start) / (end - start)).clamp(0.0, 1.0);
    t * t * t.mul_add(-2.0, 3.0)
}

pub(in crate::canvas) fn mark(edges: &mut [EdgeGeometry]) {
    let marks = levels(edges, |edge| edge.pair_count, EdgeGeometry::samples);
    for (edge, levels) in edges.iter_mut().zip(marks) {
        edge.crowd = levels;
    }
}

pub(in crate::canvas) fn levels<T>(
    routes: &[T],
    strength: impl Fn(&T) -> usize,
    points: impl Fn(&T) -> [CanvasPoint; 5],
) -> Vec<Levels> {
    let mut ranked: Vec<_> = routes.iter().enumerate().collect();
    ranked.sort_unstable_by_key(|(i, route)| (std::cmp::Reverse(strength(route)), *i));
    let mut samples = Vec::with_capacity(ranked.len().saturating_mul(5));
    for (rank, (_, route)) in ranked.iter().enumerate() {
        samples.extend(
            points(route)
                .into_iter()
                .enumerate()
                .map(|(sample, point)| Sample {
                    key: morton(point),
                    member: Member {
                        rank,
                        mask: 1 << sample,
                    },
                }),
        );
    }
    samples.sort_unstable_by_key(|sample| (sample.key, sample.member.rank));
    let mut levels = vec![[0; 5]; ranked.len()];
    group(&samples, &mut levels);
    let mut ordered = vec![[0; 5]; ranked.len()];
    for ((index, _), result) in ranked.into_iter().zip(levels) {
        if let Some(slot) = ordered.get_mut(index) {
            *slot = result;
        }
    }
    ordered
}

#[derive(Clone, Copy)]
struct Member {
    rank: usize,
    mask: u8,
}

struct Sample {
    key: u64,
    member: Member,
}

#[derive(Default)]
struct Representatives([Option<Member>; QUOTA]);

impl Representatives {
    fn insert(&mut self, mut member: Member) -> Option<Member> {
        for slot in &mut self.0 {
            match slot {
                Some(saved) if saved.rank == member.rank => {
                    saved.mask |= member.mask;
                    return None;
                }
                Some(saved) if saved.rank > member.rank => std::mem::swap(saved, &mut member),
                Some(_) => (),
                None => {
                    *slot = Some(member);
                    return None;
                }
            }
        }
        Some(member)
    }
}

fn group(samples: &[Sample], levels: &mut [Levels]) -> Representatives {
    let mut kept = Representatives::default();
    let Some((first, last)) = samples.first().zip(samples.last()) else {
        return kept;
    };
    let bits = u64::BITS.saturating_sub((first.key ^ last.key).leading_zeros());
    let level = bits.div_ceil(2);
    if level == 0 {
        for sample in samples {
            keep(&mut kept, levels, (sample.member, 1));
        }
        return kept;
    }
    let shift = level.saturating_sub(1).saturating_mul(2);
    let mut remaining = samples;
    while let Some(first) = remaining.first() {
        let child = first.key >> shift;
        let split = remaining.partition_point(|sample| sample.key >> shift == child);
        let (child, rest) = remaining.split_at(split);
        for member in group(child, levels).0.into_iter().flatten() {
            keep(
                &mut kept,
                levels,
                (member, u8::try_from(level.saturating_add(1)).unwrap_or(33)),
            );
        }
        remaining = rest;
    }
    kept
}

fn keep(kept: &mut Representatives, levels: &mut [Levels], (member, level): (Member, u8)) {
    let marks = kept
        .insert(member)
        .and_then(|hidden| Some((hidden.mask, levels.get_mut(hidden.rank)?)));
    if let Some((mask, marks)) = marks {
        for (i, mark) in marks.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                *mark = level;
            }
        }
    }
}

fn morton(point: CanvasPoint) -> u64 {
    spread(quantize(point.x())) | (spread(quantize(point.y())) << 1)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "насыщение f32 до i32 на сетке Мортона"
)]
fn quantize(coord: f32) -> u32 {
    let cell = (coord * GRID_SCALE).floor() as i32;
    u32::from_ne_bytes(cell.to_ne_bytes()) ^ (1 << 31)
}

fn spread(value: u32) -> u64 {
    let value = u64::from(value);
    let value = (value | value << 16) & 0x0000_ffff_0000_ffff;
    let value = (value | value << 8) & 0x00ff_00ff_00ff_00ff;
    let value = (value | value << 4) & 0x0f0f_0f0f_0f0f_0f0f;
    let value = (value | value << 2) & 0x3333_3333_3333_3333;
    (value | value << 1) & 0x5555_5555_5555_5555
}

#[cfg(test)]
mod tests {
    use super::CrowdCoverage;

    #[test]
    fn overlapping_routes_reappear_gradually_then_all_reach_full_detail() {
        let overlap = |zoom, count| CrowdCoverage::new(zoom).for_edge([1; 5], count);
        assert!(overlap(0.10, 1).is_none());
        let strong = overlap(0.10, 16).expect("сильная связь появляется раньше слабой");
        let next = overlap(0.20, 16).expect("сильная связь остаётся видимой");
        let weak = overlap(0.20, 1).expect("слабая связь уже появляется");
        assert!(0.0 < strong[0] && strong[0] < next[0] && next[0] < 1.0);
        assert!(0.0 < weak[0] && weak[0] < next[0]);
        for count in [1, 16] {
            assert_eq!(overlap(0.40, count), Some([1.0; 5]));
        }
    }
}
