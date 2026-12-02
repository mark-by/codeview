use std::collections::BTreeSet;
use std::ops::Range;

use crate::geometry::Dimensions;

#[derive(Default)]
pub(super) struct Packing {
    pub(super) size: Dimensions,
    pub(super) positions: Vec<(f64, f64)>,
}

/// Пробы ширины из f1329; при равной оценке остаётся первая.
pub(super) fn pack(
    cards: impl Iterator<Item = (Dimensions, usize)>,
    gap: Dimensions,
    score: impl Fn(Dimensions) -> f64,
) -> Packing {
    let mut order: Vec<_> = cards.enumerate().collect();
    // f6681 сравнивает ранг пути +32 только при равных размерах.
    order.sort_by(|(_, (a, a_rank)), (_, (b, b_rank))| {
        b.height
            .total_cmp(&a.height)
            .then_with(|| b.width.total_cmp(&a.width))
            .then_with(|| a_rank.cmp(b_rank))
    });
    let sizes = order.iter().map(|(_, (size, _))| *size);
    let (area, widest) = sizes.clone().fold((0.0, 0.0_f64), |(area, widest), size| {
        let padded = padded(size, gap);
        let footprint = padded.width * padded.height;
        (area + footprint, widest.max(padded.width))
    });
    let mut previous_width = 0.0;
    let mut best_score = f64::INFINITY;
    let capacity = sizes.size_hint().0;
    let mut best = Packing {
        positions: Vec::with_capacity(capacity),
        ..Packing::default()
    };
    let mut trial = Vec::with_capacity(capacity);
    let mut skyline = Vec::new();
    'widths: for multiplier in [0.6, 0.8, 1.0, 1.25, 1.5, 2.0] {
        let width = widest.max(multiplier * area.sqrt()).ceil();
        if width <= previous_width {
            continue;
        }
        previous_width = width;
        skyline.clear();
        skyline.push(Segment {
            left: 0.0,
            right: width,
            top: 0.0,
        });
        trial.clear();
        let mut bounds = Dimensions::default();
        for size in sizes.clone() {
            let Some((x, y)) = place(&mut skyline, padded(size, gap)) else {
                continue 'widths;
            };
            bounds.width = bounds.width.max(x + size.width);
            bounds.height = bounds.height.max(y + size.height);
            trial.push((x, y));
        }
        let trial_score = score(bounds);
        if trial_score < best_score {
            best_score = trial_score;
            best.size = bounds;
            std::mem::swap(&mut best.positions, &mut trial);
        }
    }
    trial.clear();
    trial.resize(best.positions.len(), (0.0, 0.0));
    for ((index, _), position) in order.into_iter().zip(best.positions.drain(..)) {
        if let Some(slot) = trial.get_mut(index) {
            *slot = position;
        }
    }
    best.positions = trial;
    best
}

/// У рамок колонки не перекрываются по x, поэтому их можно сдвигать по y независимо.
pub(super) fn pack_columns(
    sizes: &(impl Iterator<Item = Dimensions> + Clone),
    gap: Dimensions,
    score: impl Fn(Dimensions) -> f64,
) -> Packing {
    let (area, widest) = sizes.clone().fold((0.0, 1.0_f64), |(area, widest), size| {
        let size = padded(size, gap);
        (
            size.width.mul_add(size.height, area),
            widest.max(size.width),
        )
    });
    let len = sizes.clone().count();
    let mut counts = BTreeSet::from([1]);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Число колонок ограничено числом узлов"
    )]
    for scale in [0.6, 0.8, 1.0, 1.25, 1.5, 2.0] {
        counts.insert(((scale * area.sqrt() / widest).round() as usize).clamp(1, len.max(1)));
    }
    let mut best = Packing::default();
    let mut best_score = f64::INFINITY;
    for count in counts {
        let trial = column_trial(sizes.clone(), gap, count);
        let trial_score = score(trial.size);
        if trial_score < best_score {
            best = trial;
            best_score = trial_score;
        }
    }
    best
}

fn column_trial(sizes: impl Iterator<Item = Dimensions>, gap: Dimensions, count: usize) -> Packing {
    let mut columns = vec![Dimensions::default(); count];
    let mut slots = Vec::with_capacity(sizes.size_hint().0);
    for size in sizes {
        if let Some((index, column)) = columns
            .iter_mut()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.height.total_cmp(&b.height))
        {
            slots.push((index, column.height));
            column.width = column.width.max(size.width);
            column.height += size.height + gap.height;
        }
    }
    let mut size = Dimensions::default();
    for column in &mut columns {
        let x = size.width;
        size.width += column.width + gap.width;
        size.height = size.height.max(column.height);
        column.width = x;
    }
    let positions = slots
        .into_iter()
        .filter_map(|(index, y)| {
            columns
                .get(index)
                .map(|column| (column.width, (size.height - column.height).mul_add(0.5, y)))
        })
        .collect();
    size.width = (size.width - gap.width).max(0.0);
    size.height = (size.height - gap.height).max(0.0);
    Packing { size, positions }
}

pub(super) fn compactness(size: Dimensions) -> f64 {
    // f1329 округляет произведения отдельно перед сложением.
    let longest_squared = size.width.max(size.height).powi(2);
    let area_penalty = 0.1 * size.width * size.height;
    longest_squared + area_penalty
}

#[derive(Clone, Copy)]
struct Segment {
    left: f64,
    right: f64,
    top: f64,
}

struct Slot {
    covered: Range<usize>,
    left: f64,
    top: f64,
    last: Segment,
}

fn padded(size: Dimensions, gap: Dimensions) -> Dimensions {
    Dimensions::new(
        (size.width + gap.width).max(1.0),
        (size.height + gap.height).max(1.0),
    )
}

fn lowest_slot(skyline: &[Segment], width_needed: f64) -> Option<Slot> {
    let width = skyline.last()?.right;
    let mut best: Option<Slot> = None;
    let mut tail = skyline;
    let suffixes = std::iter::from_fn(|| {
        let current = tail;
        let (first, rest) = current.split_first()?;
        tail = rest;
        Some((first, current))
    });
    for (start, (first, tail)) in suffixes.enumerate() {
        let right = first.left + width_needed;
        if right > width {
            break;
        }
        let count = tail.partition_point(|part| part.left < right);
        let (covered, remaining) = tail.split_at_checked(count)?;
        let top = covered.iter().map(|part| part.top).fold(0.0, f64::max);
        if best.as_ref().is_none_or(|slot| top < slot.top) {
            best = Some(Slot {
                covered: start..skyline.len().saturating_sub(remaining.len()),
                left: first.left,
                top,
                last: *covered.last()?,
            });
        }
    }
    best
}

fn place(skyline: &mut Vec<Segment>, size: Dimensions) -> Option<(f64, f64)> {
    let slot = lowest_slot(skyline, size.width)?;
    let right = slot.left + size.width;
    let raised = Segment {
        left: slot.left,
        right,
        top: slot.top + size.height,
    };
    let remainder = (right < slot.last.right).then_some(Segment {
        left: right,
        ..slot.last
    });
    skyline.splice(slot.covered, std::iter::once(raised).chain(remainder));
    Some((slot.left, slot.top))
}
