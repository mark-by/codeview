use gpui_kit::{Hsla, rgb};

/// Возвращает фон для текста из палитры подсветки исходников.
pub fn code_paper() -> Hsla {
    rgb(0x0002_0202).into()
}

pub(super) fn dependency_edge() -> Hsla {
    rgb(0x0047_5a71).into()
}

/// Цвет типа файла в обычном обзоре, независимо от selection и Git.
pub(super) fn file_colour(path: &str) -> Hsla {
    let extension = std::path::Path::new(path)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default();
    // У всех расширений в таблице kind.rs не больше шести ASCII-байтов.
    let mut lower = [0; 6];
    let extension = lower.get_mut(..extension.len()).map_or("", |out| {
        out.copy_from_slice(extension.as_bytes());
        out.make_ascii_lowercase();
        std::str::from_utf8(out).unwrap_or_default()
    });
    rgb(match extension {
        "ts" | "mts" | "cts" => 0x0031_78c6,
        "tsx" => 0x004f_b3e8,
        "js" | "mjs" | "cjs" => 0x00f1_e05a,
        "jsx" => 0x00c9_a63b,
        "rs" => 0x00de_a584,
        "go" => 0x0000_add8,
        "swift" => 0x00f0_5138,
        "py" | "pyi" | "pyw" => 0x004b_8bbe,
        "rb" => 0x00cc_342d,
        "java" => 0x00b0_7219,
        "kt" | "kts" => 0x00a9_7bff,
        "c" | "h" => 0x0088_88aa,
        "cc" | "cpp" | "hpp" | "cxx" | "hh" | "hxx" | "cppm" | "ixx" | "mpp" | "ccm" | "cxxm"
        | "txx" => 0x00f3_4b7d,
        "m" | "mm" => 0x006c_7ee1,
        "cs" => 0x003f_a34d,
        "php" | "phtml" => 0x0077_7bb4,
        "sh" | "zsh" | "bash" => 0x0089_e051,
        "css" | "scss" => 0x008a_63d2,
        "html" => 0x00e3_4c26,
        "vue" => 0x0041_b883,
        "svelte" => 0x00ff_6a3d,
        "astro" => 0x00bc_52ee,
        "wgsl" | "glsl" | "metal" => 0x005f_c9b0,
        _ => 0x0074_7b83,
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_uses_filename_not_directory_or_change_accent() {
        for (path, expected) in [
            ("pkg.py/lib.RS", 0x00de_a584),
            ("stubs/lib.pyi", 0x004b_8bbe),
            ("ui/Panel.svelte", 0x00ff_6a3d),
            ("vendor.rs/README", 0x0074_7b83),
            ("data/blob.unknown", 0x0074_7b83),
        ] {
            assert_eq!(file_colour(path), Hsla::from(rgb(expected)), "{path}");
        }
    }
}
