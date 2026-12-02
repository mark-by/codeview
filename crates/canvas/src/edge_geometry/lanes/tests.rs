use super::{CanvasPoint, offsets};

fn route(records: &[[f32; 4]]) -> Vec<f32> {
    offsets(
        records
            .iter()
            .map(|&[x0, y0, x1, y1]| [CanvasPoint::new(x0, y0), CanvasPoint::new(x1, y1)]),
    )
}

#[test]
fn shorter_intervals_win_and_ties_keep_input_order() {
    assert_eq!(
        route(&[
            [0.0, 0.0, 24.0, 40.0],
            [0.0, 0.0, 24.0, 20.0],
            [0.0, 0.0, 24.0, 20.0],
        ]),
        [-2.0, 0.0, 2.0],
    );
}

#[test]
fn lanes_reuse_touching_intervals_but_not_overlapping_intervals() {
    for (second_y, expected) in [(12.0, 0.0), (11.75, 2.0)] {
        assert_eq!(
            route(&[[0.0, 0.0, 24.0, 8.0], [0.0, second_y, 24.0, 20.0]]),
            [0.0, expected],
        );
    }
}

#[test]
fn forward_lanes_respect_stubs_and_backwards_lanes_are_independent() {
    assert_eq!(
        route(&[
            [0.0, 0.0, 24.0, 24.0],
            [24.0, 0.0, 0.0, 24.0],
            [24.0, 0.0, 0.0, 24.0],
            [0.0, 0.0, 24.0, 24.0],
            [0.0, 1.0, 24.0, 1.0],
            [1.0, 0.0, 17.0, 24.0],
        ]),
        [0.0, 0.0, 2.0, 2.0, 0.0, 0.0],
    );
}

#[test]
fn half_step_rounds_away_from_zero_and_exhaustion_falls_back_to_no_bend() {
    assert_eq!(
        route(&[[0.0, 0.0, 26.0, 10.0], [-26.0, 0.0, 0.0, 10.0]]),
        [1.0, -1.0]
    );
    let bends = route(&[[0.0, 0.0, 200.0, 40.0]; 66]);
    assert_eq!(
        bends.get(60..),
        Some([-60.0, 62.0, -62.0, 64.0, 0.0, 0.0].as_slice())
    );
    assert_eq!(
        route(&vec![[0.0, 0.0, 200.0, 40.0]; 200_001]),
        vec![0.0; 200_001]
    );
}
