use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use regex::{Regex, RegexBuilder};
use thiserror::Error;

/// Проверенный запрос для повторного поиска по файлам.
#[derive(Debug, Clone)]
pub struct CodeQuery {
    pattern: Regex,
    mask: Option<GlobSet>,
}

/// Поле запроса, которое не удалось скомпилировать.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum QueryError {
    /// Пользователь не ввёл текст.
    #[error("Введите текст для поиска")]
    Empty,
    /// Ошибка шаблона поиска.
    #[error("Ошибка шаблона поиска: {0}")]
    Pattern(#[source] regex::Error),
    /// Ошибка маски файлов.
    #[error("Ошибка маски файлов: {0}")]
    Mask(#[source] globset::Error),
}

impl CodeQuery {
    /// Компилирует литерал или регулярное выражение и необязательную маску.
    /// Маска без `/` проверяет имя на любой глубине, с `/` — путь от корня.
    /// Для нескольких корней путь также может начинаться с имени корня.
    /// Переключатели `(case_sensitive, regex)` относятся только к содержимому файла.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку для пустого текста, неверного шаблона или маски.
    pub fn compile(
        pattern: &str,
        (case_sensitive, regex): (bool, bool),
        mask: &str,
    ) -> Result<Self, QueryError> {
        if pattern.is_empty() {
            return Err(QueryError::Empty);
        }
        let literal;
        let expression = if regex {
            pattern
        } else {
            literal = regex::escape(pattern);
            &literal
        };
        let pattern = RegexBuilder::new(expression)
            .case_insensitive(!case_sensitive)
            .build()
            .map_err(QueryError::Pattern)?;
        let mask = compile_mask(mask.trim()).map_err(QueryError::Mask)?;
        Ok(Self { pattern, mask })
    }

    pub(super) fn includes(&self, path: &str) -> bool {
        self.mask.as_ref().is_none_or(|mask| mask.is_match(path))
    }

    pub(super) const fn pattern(&self) -> &Regex {
        &self.pattern
    }
}

fn compile_mask(mask: &str) -> Result<Option<GlobSet>, globset::Error> {
    if mask.is_empty() {
        return Ok(None);
    }
    let recursive;
    let path = if mask.contains('/') {
        mask
    } else {
        recursive = format!("**/{mask}");
        &recursive
    };
    let glob = GlobBuilder::new(path).literal_separator(true).build()?;
    GlobSetBuilder::new().add(glob).build().map(Some)
}
