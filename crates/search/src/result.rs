/// Результат поиска с различением пустого ввода и отсутствия совпадений.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SearchOutcome<T> {
    /// Пустой запрос не запускает обход индекса.
    EmptyQuery,
    /// Непустой запрос выполнен, но совпадений нет.
    NoMatches,
    /// Совпадения перечислены в детерминированном порядке.
    Matches(Vec<T>),
}

impl<T> SearchOutcome<T> {
    pub(crate) fn from_matches(matches: Vec<T>) -> Self {
        if matches.is_empty() {
            Self::NoMatches
        } else {
            Self::Matches(matches)
        }
    }
}
