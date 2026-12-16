use gpui_kit::{Hsla, Rgba};

use super::SyntaxClass;

const COLORS: [[f32; 3]; 10] = [
    [0.788, 0.820, 0.851],
    [1.000, 0.482, 0.447],
    [0.647, 0.839, 1.000],
    [0.545, 0.580, 0.620],
    [0.475, 0.753, 1.000],
    [1.000, 0.651, 0.341],
    [0.824, 0.659, 1.000],
    [0.553, 0.588, 0.627],
    [0.494, 0.906, 0.529],
    [0.941, 0.965, 0.988],
];

impl SyntaxClass {
    pub(crate) fn ink(self) -> Hsla {
        let [first @ .., last] = &COLORS;
        // Как `classes[min(class, 9)]` в WGSL.
        opaque_srgb(*first.get(usize::from(self.index())).unwrap_or(last))
    }
}

fn opaque_srgb([r, g, b]: [f32; 3]) -> Hsla {
    Rgba { r, g, b, a: 1.0 }.into()
}

#[cfg(test)]
mod tests {
    use super::SyntaxClass;
    use gpui_kit::{Rgba, rgb};

    #[test]
    fn assigns_original_srgb_ink_by_class_and_clamps_to_last_entry() {
        for (index, expected) in [
            (0, 0x00c9_d1d9),
            (1, 0x00ff_7b72),
            (2, 0x00a5_d6ff),
            (3, 0x008b_949e),
            (4, 0x0079_c0ff),
            (5, 0x00ff_a657),
            (6, 0x00d2_a8ff),
            (7, 0x008d_96a0),
            (8, 0x007e_e787),
            (9, 0x00f0_f6fc),
            (15, 0x00f0_f6fc),
        ] {
            let ink = Rgba::from(SyntaxClass(index).ink());
            let expected = rgb(expected);
            assert!((ink.r - expected.r).abs() <= 0.5 / 255.0, "red: {index}");
            assert!((ink.g - expected.g).abs() <= 0.5 / 255.0, "green: {index}");
            assert!((ink.b - expected.b).abs() <= 0.5 / 255.0, "blue: {index}");
            assert!((ink.a - 1.0).abs() <= f32::EPSILON, "alpha: {index}");
        }
    }
}
