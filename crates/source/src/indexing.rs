use std::{path::Path, sync::Arc};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

use crate::SourceError;

fn is_artifact_directory(path: &Path) -> bool {
    match path.file_name().and_then(|name| name.to_str()) {
        Some("debug" | "release") => path.parent().is_some_and(|dir| {
            dir.ends_with("target")
                || dir.parent().is_some_and(|root| root.ends_with("target"))
                    && dir
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.split('-').count() >= 3)
        }),
        Some("cache" | "unplugged") => path.parent().is_some_and(|dir| dir.ends_with(".yarn")),
        Some("composer") => path.ends_with("vendor/composer"),
        Some("providers" | "modules") => {
            path.parent().is_some_and(|dir| dir.ends_with(".terraform"))
        }
        Some(
            "node_modules" | ".pnpm-store" | "__pycache__" | ".pytest_cache" | ".mypy_cache"
            | ".ruff_cache" | ".parcel-cache" | ".turbo" | ".next" | ".nuxt" | "CMakeFiles"
            | ".venv" | ".gradle" | ".dart_tool",
        ) => true,
        _ => false,
    }
}

fn is_artifact_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    matches!(name, ".DS_Store" | ".rustc_info.json" | "CMakeCache.txt")
        || path.ends_with("obj/project.assets.json")
        || (name.ends_with(".AssemblyInfo.cs") || name.ends_with(".GlobalUsings.g.cs"))
            && path.ancestors().any(|dir| dir.ends_with("obj"))
        || [
            ".min.js",
            ".min.css",
            ".js.map",
            ".mjs.map",
            ".cjs.map",
            ".css.map",
            ".tsbuildinfo",
        ]
        .iter()
        .any(|suffix| name.ends_with(suffix))
        || matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some(
                "o" | "rlib"
                    | "rmeta"
                    | "pyc"
                    | "pyo"
                    | "class"
                    | "jar"
                    | "exe"
                    | "dll"
                    | "dylib"
                    | "so"
                    | "wasm"
                    | "pdb"
                    | "nupkg"
            )
        )
}

/// Проверяет весь набор масок тем же способом, что и обход корня.
///
/// # Errors
/// Возвращает ошибку для пустой строки, нескольких строк или неверной маски.
pub fn validate_exclusion_patterns(patterns: &[String]) -> Result<(), SourceError> {
    compile(patterns).map(drop)
}

fn compile(patterns: &[String]) -> Result<GlobSet, SourceError> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        if pattern.trim().is_empty() || pattern.contains(['\0', '\n', '\r']) {
            return Err(SourceError::InvalidPattern(pattern.clone()));
        }
        let glob = GlobBuilder::new(pattern).literal_separator(true).build()?;
        builder.add(glob);
    }
    Ok(builder.build()?)
}

/// Правила одного корня. Маски сопоставляются с путями относительно корня.
#[derive(Debug, Clone)]
pub struct IndexingRules {
    pub(crate) respect_gitignore: bool,
    exclusions: Arc<GlobSet>,
}

impl Default for IndexingRules {
    fn default() -> Self {
        Self {
            respect_gitignore: true,
            exclusions: Arc::new(GlobSet::empty()),
        }
    }
}

impl IndexingRules {
    /// Компилирует маски до постановки операции в очередь.
    ///
    /// # Errors
    /// Возвращает ошибку, если набор масок некорректен.
    pub fn new(
        respect_gitignore: bool,
        patterns: impl AsRef<[String]>,
    ) -> Result<Self, SourceError> {
        Ok(Self {
            respect_gitignore,
            exclusions: Arc::new(compile(patterns.as_ref())?),
        })
    }

    /// Проверяет предков и при точечной сверке, когда обход их не посещает.
    pub(crate) fn is_artifact(path: &Path, is_dir: bool) -> bool {
        let directory = if is_dir {
            Some(path)
        } else {
            if is_artifact_file(path) {
                return true;
            }
            path.parent()
        };
        directory.is_some_and(|dir| dir.ancestors().any(is_artifact_directory))
    }

    pub(crate) fn excludes(&self, path: &Path) -> bool {
        !self.exclusions.is_empty()
            && path
                .ancestors()
                .any(|part| !part.as_os_str().is_empty() && self.exclusions.is_match(part))
    }
}
