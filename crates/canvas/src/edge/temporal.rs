use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

use crate::canvas::edge_geometry::RouteInk;

const FADE: Duration = Duration::from_millis(120);
const HANDOFF: Duration = Duration::from_millis(64);
const HANDOFF_OPACITY: f32 = 0.5;

#[derive(Default)]
pub(super) struct RouteFades {
    slots: BTreeMap<usize, Slot>,
    pending: VecDeque<(usize, RouteInk)>,
}

struct Slot {
    coverage: RouteInk,
    motion: Option<Fade>,
}

#[derive(Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    leaving: bool,
    start: Instant,
    duration: Duration,
}

impl Fade {
    fn opacity(self, now: Instant) -> f32 {
        let progress = (now.saturating_duration_since(self.start).as_secs_f32()
            / self.duration.as_secs_f32())
        .min(1.0);
        (self.to - self.from).mul_add(progress, self.from)
    }

    fn end(self) -> Instant {
        self.start.checked_add(self.duration).unwrap_or(self.start)
    }
}

impl Slot {
    fn retarget(&mut self, now: Instant, next: Fade) {
        let from = self.motion.map_or(1.0, |motion| motion.opacity(now));
        self.motion = Some(Fade {
            from,
            to: if next.leaving {
                next.to.min(from)
            } else {
                next.to
            },
            ..next
        });
    }

    fn leaving(&self) -> bool {
        self.motion.is_some_and(|motion| motion.leaving)
    }
}

impl RouteFades {
    pub(super) fn cull(&mut self, mut visible: impl FnMut(usize, RouteInk) -> bool) {
        self.slots.retain(|&id, slot| visible(id, slot.coverage));
    }

    pub(super) fn reset(&mut self, targets: impl Iterator<Item = (usize, RouteInk)>) {
        self.pending.clear();
        self.slots.clear();
        self.slots.extend(targets.map(|(id, coverage)| {
            (
                id,
                Slot {
                    coverage,
                    motion: None,
                },
            )
        }));
    }

    pub(super) fn retarget(
        &mut self,
        targets: impl Iterator<Item = (usize, RouteInk)>,
        (now, limit): (Instant, usize),
    ) {
        let targets: BTreeMap<_, _> = targets.collect();
        self.pending.clear();
        self.slots.retain(|id, slot| {
            slot.motion.is_none_or(|fade| {
                if fade.leaving {
                    now < fade.end()
                } else {
                    targets.contains_key(id) || fade.opacity(now) > 0.0
                }
            })
        });
        // Если лимит снизился, убираем лишние старые слоты немедленно.
        let mut excess = self.slots.len().saturating_sub(limit);
        self.slots.retain(|id, _| {
            let drop = excess > 0 && !targets.contains_key(id);
            excess = excess.saturating_sub(usize::from(drop));
            !drop
        });
        let replacements = targets
            .len()
            .saturating_sub(
                self.slots
                    .keys()
                    .filter(|id| targets.contains_key(id))
                    .count(),
            )
            .saturating_sub(limit.saturating_sub(self.slots.len()));
        let mut outgoing = 0_usize;
        for (id, slot) in &mut self.slots {
            if let Some(&coverage) = targets.get(id) {
                slot.coverage = coverage;
                if slot.leaving() {
                    slot.retarget(
                        now,
                        Fade {
                            from: 0.0,
                            to: 1.0,
                            leaving: false,
                            start: now,
                            duration: FADE,
                        },
                    );
                }
            } else if !slot.leaving() {
                let handoff = outgoing < replacements;
                let delay = if handoff && outgoing % 2 == 1 {
                    HANDOFF
                } else {
                    Duration::ZERO
                };
                slot.retarget(
                    now,
                    Fade {
                        from: 0.0,
                        to: if handoff { HANDOFF_OPACITY } else { 0.0 },
                        leaving: true,
                        start: now.checked_add(delay).unwrap_or(now),
                        duration: if handoff { HANDOFF } else { FADE },
                    },
                );
                outgoing = outgoing.saturating_add(1);
            }
        }
        self.pending.extend(
            targets
                .into_iter()
                .filter(|(id, _)| !self.slots.contains_key(id)),
        );
        for _ in self.slots.len()..limit {
            if !self.admit((now, 0.0), now) {
                break;
            }
        }
    }

    fn admit(&mut self, (start, from): (Instant, f32), now: Instant) -> bool {
        let Some((id, coverage)) = self.pending.pop_front() else {
            return false;
        };
        let duration = if from > 0.0 { HANDOFF } else { FADE };
        self.slots.insert(
            id,
            Slot {
                coverage,
                motion: (now.saturating_duration_since(start) < duration).then_some(Fade {
                    from,
                    to: 1.0,
                    leaving: false,
                    start,
                    duration,
                }),
            },
        );
        true
    }

    pub(super) fn advance(&mut self, now: Instant) {
        let mut released = Vec::new();
        self.slots.retain(|_, slot| {
            if let Some(fade) = slot.motion
                && now >= fade.end()
            {
                if slot.leaving() {
                    released.push((fade.end(), fade.to));
                    return false;
                }
                slot.motion = None;
            }
            true
        });
        released.sort_by_key(|&(end, _)| end);
        for transition in released {
            if !self.admit(transition, now) {
                break;
            }
        }
    }

    pub(super) fn is_active(&self) -> bool {
        self.slots.values().any(|slot| slot.motion.is_some())
    }

    pub(super) fn frame(&self, now: Instant) -> impl Iterator<Item = (usize, RouteInk, f32)> + '_ {
        self.slots.iter().filter_map(move |(&id, slot)| {
            let opacity = slot.motion.map_or(1.0, |fade| fade.opacity(now));
            (opacity > 0.0).then_some((id, slot.coverage, opacity))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{RouteFades, RouteInk};
    use crate::canvas::edge_geometry::EdgeCoverage;

    const INK: RouteInk = RouteInk {
        coverage: EdgeCoverage::Sampled([1.0; 5]),
        width: 3.0,
    };

    #[test]
    fn temporal_budget_hands_off_only_after_outgoing_fades() {
        let start = Instant::now();
        let mut fades = RouteFades::default();
        fades.reset(std::iter::once((0, INK)));
        let change = start + Duration::from_secs(1);
        fades.retarget(std::iter::once((1, INK)), (change, 1));

        let during: Vec<_> = fades.frame(change + Duration::from_millis(32)).collect();
        let [(route, _, opacity)] = during.as_slice() else {
            panic!("один занятый слот: {during:?}");
        };
        assert_eq!(*route, 0);
        assert!(0.0 < *opacity && *opacity < 1.0);
        let settled = change + Duration::from_millis(300);
        fades.advance(settled);
        assert_eq!(fades.frame(settled).collect::<Vec<_>>(), [(1, INK, 1.0)]);
        assert!(!fades.is_active());
    }

    #[test]
    fn reversal_continues_from_current_opacity_and_discards_obsolete_target() {
        let start = Instant::now();
        let mut fades = RouteFades::default();
        fades.reset([(0, INK), (1, INK)].into_iter());
        fades.retarget([(0, INK), (2, INK)].into_iter(), (start, 2));
        let reversal = start + Duration::from_millis(60);
        let before: Vec<_> = fades.frame(reversal).collect();
        fades.retarget([(0, INK), (1, INK)].into_iter(), (reversal, 2));

        assert_eq!(fades.frame(reversal).collect::<Vec<_>>(), before);
        let [(0, _, unchanged), (1, _, reversing)] = before.as_slice() else {
            panic!("переход должен сохранить оба исходных маршрута");
        };
        assert_eq!(unchanged.to_bits(), 1.0_f32.to_bits());
        assert!((0.0..1.0).contains(reversing));
        let next = reversal + Duration::from_millis(32);
        let Some((_, _, recovering)) = fades.frame(next).find(|(id, _, _)| *id == 1) else {
            panic!("исходный маршрут должен проявиться после разворота");
        };
        assert!(recovering > *reversing);
        let settled = reversal + Duration::from_millis(240);
        fades.advance(settled);
        assert_eq!(
            fades.frame(settled).collect::<Vec<_>>(),
            [(0, INK, 1.0), (1, INK, 1.0)]
        );
        assert!(!fades.is_active());
    }

    #[test]
    fn saturated_handoff_keeps_ink_at_each_sixty_hertz_frame() {
        let start = Instant::now();
        let mut fades = RouteFades::default();
        let bundle = RouteInk {
            coverage: EdgeCoverage::Sampled([1.0, 0.6, 0.3, 0.6, 1.0]),
            width: 5.0,
        };
        fades.reset([(0, bundle), (1, INK)].into_iter());
        fades.retarget([(2, INK), (3, bundle)].into_iter(), (start, 2));
        for frame in 0..=18 {
            let now = start + Duration::from_micros(16_667 * frame);
            fades.advance(now);
            let routes: Vec<_> = fades.frame(now).collect();
            let ink: f32 = routes.iter().map(|(_, _, opacity)| opacity).sum();
            assert!(routes.len() <= 2);
            assert!(ink >= 0.9, "frame {frame}: aggregate opacity {ink}");
            for (id, ink, _) in routes {
                assert_eq!(ink, if matches!(id, 0 | 3) { bundle } else { INK });
            }
        }
    }

    #[test]
    fn saturated_churn_is_staggered_and_uses_only_latest_targets() {
        let start = Instant::now();
        let mut fades = RouteFades::default();
        fades.reset((0..4).map(|id| (id, INK)));
        for update in 0..10_u64 {
            let now = start + Duration::from_millis(update * 5);
            let first = 10 + usize::try_from(update).expect("индекс обновления") * 4;
            fades.retarget((first..first + 4).map(|id| (id, INK)), (now, 4));
        }

        for elapsed in 120..216 {
            let now = start + Duration::from_millis(elapsed);
            fades.advance(now);
            let routes: Vec<_> = fades.frame(now).map(|(id, _, _)| id).collect();
            assert!((1..=4).contains(&routes.len()));
            assert!(routes.iter().all(|id| *id < 4 || (46..50).contains(id)));
        }
        let settled = start + Duration::from_millis(400);
        fades.advance(settled);
        assert_eq!(
            fades
                .frame(settled)
                .map(|(id, _, _)| id)
                .collect::<Vec<_>>(),
            [46, 47, 48, 49]
        );
        assert!(!fades.is_active());
    }
}
