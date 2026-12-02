//! Метки плотности привязаны к мировой сетке, а не к положению viewport.

use super::EdgeGeometry;
use crate::CanvasPoint;

const QUOTA: usize = 2;
const GRID_SCALE: f32 = 16.0;
const CELL_PX: f32 = 20.0;
const FADE_END: f32 = 5.0;
pub(crate) const MIN_COVERAGE: f32 = 0.002;

pub(super) type Levels = [u8; 5];

pub(crate) struct CrowdCoverage([f32; 34]);

impl CrowdCoverage {
    pub(crate) fn new(zoom: f32) -> Self {
        let mut cell = zoom / GRID_SCALE;
        let mut coverage = [1.0; 34];
        for value in coverage.iter_mut().skip(1) {
            let t = ((cell - CELL_PX) / ((FADE_END - 1.0) * CELL_PX)).clamp(0.0, 1.0);
            *value = t * t * (3.0 - 2.0 * t);
            cell *= 2.0;
        }
        Self(coverage)
    }

    pub(super) fn for_edge(&self, levels: Levels) -> Option<[f32; 5]> {
        let coverage = levels.map(|level| self.0.get(usize::from(level)).copied().unwrap_or(1.0));
        coverage
            .iter()
            .any(|&value| value >= MIN_COVERAGE)
            .then_some(coverage)
    }
}

pub(crate) fn mark(edges: &mut [EdgeGeometry]) {
    let mut ranked: Vec<_> = edges.iter_mut().enumerate().collect();
    ranked.sort_unstable_by_key(|(i, edge)| (std::cmp::Reverse(edge.count), *i));
    let mut samples = Vec::with_capacity(ranked.len() * 5);
    for (rank, (_, edge)) in ranked.iter().enumerate() {
        samples.extend(
            edge.world
                .samples()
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
    for ((_, edge), result) in ranked.into_iter().zip(levels) {
        edge.crowd = result;
    }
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
    let bits = u64::BITS - (first.key ^ last.key).leading_zeros();
    let level = bits.div_ceil(2);
    if level == 0 {
        for sample in samples {
            keep(&mut kept, levels, (sample.member, 1));
        }
        return kept;
    }
    let shift = 2 * (level - 1);
    let mut remaining = samples;
    while let Some(first) = remaining.first() {
        let child = first.key >> shift;
        let split = remaining.partition_point(|sample| sample.key >> shift == child);
        let (child, rest) = remaining.split_at(split);
        for member in group(child, levels).0.into_iter().flatten() {
            keep(
                &mut kept,
                levels,
                (member, u8::try_from(level + 1).unwrap_or(33)),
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
