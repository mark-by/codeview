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

#[derive(Debug)]
struct Exclusions {
    entries: GlobSet,
    directories: GlobSet,
}

fn compile(patterns: &[String]) -> Result<Exclusions, SourceError> {
    let mut entries = GlobSetBuilder::new();
    let mut directories = GlobSetBuilder::new();
    for pattern in patterns {
        let directory = pattern.strip_suffix('/');
        let glob = directory.unwrap_or(pattern);
        let rooted = glob.strip_prefix('/');
        let glob = rooted.unwrap_or(glob);
        if glob.trim().is_empty() || pattern.contains(['\0', '\n', '\r']) {
            return Err(SourceError::InvalidPattern(pattern.clone()));
        }
        let unanchored;
        let glob = if rooted.is_none() && !glob.contains('/') {
            unanchored = format!("**/{glob}");
            &unanchored
        } else {
            glob
        };
        let glob = GlobBuilder::new(glob).literal_separator(true).build()?;
        if directory.is_some() {
            directories.add(glob);
        } else {
            entries.add(glob);
        }
    }
    Ok(Exclusions {
        entries: entries.build()?,
        directories: directories.build()?,
    })
}

/// Правила одного корня. Маска без `/` в начале и внутри проверяет имя на любой глубине.
/// Начальный `/` задаёт путь от корня. Конечный `/` ограничивает маску каталогами.
#[derive(Debug, Clone)]
pub struct IndexingRules {
    pub(crate) respect_gitignore: bool,
    exclusions: Arc<Exclusions>,
}

impl Default for IndexingRules {
    fn default() -> Self {
        Self {
            respect_gitignore: true,
            exclusions: Arc::new(Exclusions {
                entries: GlobSet::empty(),
                directories: GlobSet::empty(),
            }),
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

    pub(crate) fn excludes(&self, path: &Path, is_dir: bool) -> bool {
        (!self.exclusions.entries.is_empty() || !self.exclusions.directories.is_empty())
            && path
                .ancestors()
                .take_while(|part| !part.as_os_str().is_empty())
                .enumerate()
                .any(|(depth, part)| {
                    self.exclusions.entries.is_match(part)
                        || (is_dir || depth != 0) && self.excludes_directory(part)
                })
    }

    pub(crate) fn excludes_directory(&self, path: &Path) -> bool {
        self.exclusions.directories.is_match(path)
    }
}
