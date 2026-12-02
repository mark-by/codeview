use crate::{Rect, geometry::Dimensions};

/// Полосы f2927 в исходном порядке положительных весов.
pub(super) fn arrange(weights: &[f64], mut bounds: Rect) -> Vec<Rect> {
    let mut rects = Vec::with_capacity(weights.len());
    let area = bounds.width() * bounds.height();
    let sum: f64 = weights.iter().sum();
    if area <= 0.0 || sum <= 0.0 {
        return vec![empty_at(bounds); weights.len()];
    }

    let scale = area / sum;
    let areas: Vec<_> = weights.iter().map(|weight| weight * scale).collect();
    let mut remaining = areas.as_slice();
    while !remaining.is_empty() {
        let short = bounds.width().min(bounds.height());
        if short <= 0.0 {
            rects.resize(weights.len(), empty_at(bounds));
            break;
        }
        let Some(strip) = Strip::next(remaining, short) else {
            break;
        };
        bounds = strip.place(bounds, &mut rects);
        remaining = strip.tail;
    }
    rects
}

pub(super) const fn empty_at(bounds: Rect) -> Rect {
    Rect::new(bounds.x(), bounds.y(), Dimensions::new(0.0, 0.0))
}

struct Strip<'a> {
    areas: &'a [f64],
    tail: &'a [f64],
    area: f64,
}

struct AreaStats {
    sum: f64,
    min: f64,
    max: f64,
}

impl AreaStats {
    fn including(&self, next: f64) -> Self {
        Self {
            sum: self.sum + next,
            min: self.min.min(next),
            max: self.max.max(next),
        }
    }

    fn worst(&self, length_squared: f64) -> f64 {
        let sum_squared = self.sum * self.sum;
        (sum_squared / (length_squared * self.min)).max(length_squared * self.max / sum_squared)
    }
}

impl<'a> Strip<'a> {
    fn next(areas: &'a [f64], length: f64) -> Option<Self> {
        let (&first, mut tail) = areas.split_first()?;
        let mut stats = AreaStats {
            sum: first,
            min: first,
            max: first,
        };
        let length_squared = length * length;
        let mut best = stats.worst(length_squared);
        while let Some((&next, rest)) = tail.split_first() {
            let trial = stats.including(next);
            let score = trial.worst(length_squared);
            if score > best {
                break;
            }
            (stats, best, tail) = (trial, score, rest);
        }
        let count = areas.len().saturating_sub(tail.len());
        let (areas, tail) = areas.split_at_checked(count)?;
        Some(Self {
            areas,
            tail,
            area: stats.sum,
        })
    }

    fn place(&self, bounds: Rect, output: &mut Vec<Rect>) -> Rect {
        let across_x = bounds.width() < bounds.height();
        let (length, depth) = if across_x {
            (bounds.width(), bounds.height())
        } else {
            (bounds.height(), bounds.width())
        };
        let thickness = if self.tail.is_empty() {
            depth
        } else {
            (self.area / length).min(depth)
        };
        let mut offset = 0.0;
        for &area in self.areas {
            let span = area / thickness;
            let rect = if across_x {
                Rect::new(
                    bounds.x() + offset,
                    bounds.y(),
                    Dimensions::new(span, thickness),
                )
            } else {
                Rect::new(
                    bounds.x(),
                    bounds.y() + offset,
                    Dimensions::new(thickness, span),
                )
            };
            output.push(rect);
            offset += span;
        }
        if across_x {
            Rect::new(
                bounds.x(),
                bounds.y() + thickness,
                Dimensions::new(length, depth - thickness),
            )
        } else {
            Rect::new(
                bounds.x() + thickness,
                bounds.y(),
                Dimensions::new(depth - thickness, length),
            )
        }
    }
}
