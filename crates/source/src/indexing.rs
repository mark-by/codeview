use std::{path::Path, sync::Arc};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

use crate::SourceError;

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

    pub(crate) fn excludes(&self, path: &Path) -> bool {
        !self.exclusions.is_empty()
            && path
                .ancestors()
                .any(|part| !part.as_os_str().is_empty() && self.exclusions.is_match(part))
    }
}
