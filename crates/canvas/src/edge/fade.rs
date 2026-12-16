use crate::CanvasPoint;

const LONG_EDGE_CHORD_SQUARED: f32 = 6400.0 * 6400.0;
const DEFAULT_GAP: f32 = 0.8;
const DEFAULT_VARIANCE: f32 = 0.4;
const FADE_BANDS: u8 = 12;

/// Ненулевой участок затухания, от конца кубики к её середине.
#[derive(Clone, Copy)]
pub(super) struct MiddleFade {
    full_until: f32,
    clear_from: f32,
}

impl MiddleFade {
    pub(super) fn alpha(self, t: f32) -> f32 {
        let u = ((self.clear_from - t.min(1.0 - t)) / (self.clear_from - self.full_until))
            .clamp(0.0, 1.0);
        u * u * u.mul_add(-2.0, 3.0)
    }

    pub(super) fn intersects(self, lo: f32, hi: f32) -> bool {
        lo < self.clear_from || hi > 1.0 - self.clear_from
    }

    pub(super) fn for_layout_endpoints([start, end]: [CanvasPoint; 2]) -> Option<Self> {
        let dx = end.x() - start.x();
        let dy = end.y() - start.y();
        if dx.mul_add(dx, dy * dy) < LONG_EDGE_CHORD_SQUARED {
            return None;
        }
        let gap = DEFAULT_VARIANCE
            .mul_add(endpoint_variation(start, end), DEFAULT_GAP)
            .clamp(0.0, 0.95);
        let half_gap = gap * 0.5;
        let half_softness = half_gap.min(0.5 - half_gap) * 0.5;
        Some(Self {
            full_until: 0.5 - half_gap - half_softness,
            clear_from: 0.5 - half_gap + half_softness,
        })
    }

    pub(super) fn spans(self) -> impl Iterator<Item = (std::ops::Range<f32>, f32)> {
        let step = (self.clear_from - self.full_until) / f32::from(FADE_BANDS);
        std::iter::once((0.0..self.full_until, 1.0)).chain((0..FADE_BANDS).map(move |band| {
            let start = f32::from(band);
            let kept = 1.0 - (start + 0.5) / f32::from(FADE_BANDS);
            let from = start.mul_add(step, self.full_until);
            let to = (start + 1.0).mul_add(step, self.full_until);
            (from..to, kept * kept * kept.mul_add(-2.0, 3.0))
        }))
    }
}

fn endpoint_variation(start: CanvasPoint, end: CanvasPoint) -> f32 {
    let h = start
        .x()
        .to_bits()
        .wrapping_mul(747_796_405)
        .wrapping_add(start.y().to_bits());
    let h = (h ^ (h >> 16))
        .wrapping_mul(2_246_822_519)
        .wrapping_add(end.x().to_bits());
    let h = (h ^ (h >> 13))
        .wrapping_mul(3_266_489_917)
        .wrapping_add(end.y().to_bits());
    let [a, b, _, _] = (h ^ (h >> 16)).to_le_bytes();
    (f32::from(u16::from_le_bytes([a, b])) / 65_535.0).mul_add(2.0, -1.0)
}

#[cfg(test)]
mod tests {
    use super::{CanvasPoint, MiddleFade};

    #[test]
    fn fade_matches_the_continuous_profile_from_both_ends() {
        let fade = MiddleFade {
            full_until: 0.125,
            clear_from: 0.375,
        };
        for (t, expected) in [
            (0.125, 1.),
            (0.1875, 0.84375),
            (0.25, 0.5),
            (0.3125, 0.15625),
            (0.375, 0.),
            (0.5, 0.),
        ] {
            assert!((fade.alpha(t) - expected).abs() <= f32::EPSILON);
            assert!((fade.alpha(1. - t) - expected).abs() <= f32::EPSILON);
        }
    }

    #[test]
    fn chord_cutoff_and_directed_hash_place_the_transition_in_layout_parameter_space() {
        let short = [CanvasPoint::new(0.0, 0.0), CanvasPoint::new(6399.0, 0.0)];
        assert!(MiddleFade::for_layout_endpoints(short).is_none());
        for ([ax, ay, bx, by], full_until, clear_from) in [
            ([0.0, 0.0, 6400.0, 0.0], 0.112_218_66, 0.336_655_97),
            ([0.0, 0.0, 0.0, 6400.0], 0.095_482_57, 0.286_447_7),
            ([7000.0, 0.0, 0.0, 0.0], 0.0125, 0.0375),
        ] {
            let endpoints = [CanvasPoint::new(ax, ay), CanvasPoint::new(bx, by)];
            let profile = MiddleFade::for_layout_endpoints(endpoints).expect("длинная хорда");
            let mut spans = profile.spans();
            let (solid, _) = spans.next().expect("непрозрачный конец");
            let (last, _) = spans.last().expect("полоса у прозрачного центра");
            assert!((solid.end - full_until).abs() < 0.000_001);
            assert!((last.end - clear_from).abs() < 0.000_001);
        }
    }
}
