use gpui_kit::{Hsla, rgb};

pub(crate) fn code_paper() -> Hsla {
    rgb(0x020202).into()
}

pub(crate) fn dependency_edge() -> Hsla {
    rgb(0x475a71).into()
}

/// Цвет типа файла в обычном обзоре, независимо от selection и Git.
pub(crate) fn file_colour(path: &str) -> Hsla {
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
        "ts" | "mts" | "cts" => 0x3178c6,
        "tsx" => 0x4fb3e8,
        "js" | "mjs" | "cjs" => 0xf1e05a,
        "jsx" => 0xc9a63b,
        "rs" => 0xdea584,
        "go" => 0x00add8,
        "swift" => 0xf05138,
        "py" | "pyi" | "pyw" => 0x4b8bbe,
        "rb" => 0xcc342d,
        "java" => 0xb07219,
        "kt" | "kts" => 0xa97bff,
        "c" | "h" => 0x8888aa,
        "cc" | "cpp" | "hpp" | "cxx" | "hh" | "hxx" | "cppm" | "ixx" | "mpp" | "ccm" | "cxxm"
        | "txx" => 0xf34b7d,
        "m" | "mm" => 0x6c7ee1,
        "cs" => 0x3fa34d,
        "php" | "phtml" => 0x777bb4,
        "sh" | "zsh" | "bash" => 0x89e051,
        "css" | "scss" => 0x8a63d2,
        "html" => 0xe34c26,
        "vue" => 0x41b883,
        "svelte" => 0xff6a3d,
        "astro" => 0xbc52ee,
        "wgsl" | "glsl" | "metal" => 0x5fc9b0,
        _ => 0x747b83,
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_uses_filename_not_directory_or_change_accent() {
        for (path, expected) in [
            ("pkg.py/lib.RS", 0xdea584),
            ("stubs/lib.pyi", 0x4b8bbe),
            ("ui/Panel.svelte", 0xff6a3d),
            ("vendor.rs/README", 0x747b83),
            ("data/blob.unknown", 0x747b83),
        ] {
            assert_eq!(file_colour(path), Hsla::from(rgb(expected)), "{path}");
        }
    }
}
