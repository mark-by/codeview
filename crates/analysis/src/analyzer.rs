use std::fmt;

use tree_sitter::Parser;

use crate::{AnalysisDelta, AnalysisError, AnalysisInput, Language, extract};

/// Анализатор одного языка, владеющий переиспользуемым Tree-sitter parser.
pub struct Analyzer {
    language: Language,
    parser: Parser,
}

impl Analyzer {
    /// Создаёт parser и один раз связывает его с грамматикой языка.
    ///
    /// # Errors
    ///
    /// Возвращает [`AnalysisError::Grammar`], если Tree-sitter отклонил грамматику.
    pub fn new(language: Language) -> Result<Self, AnalysisError> {
        let mut parser = Parser::new();
        parser
            .set_language(&language.grammar())
            .map_err(|source| AnalysisError::Grammar { language, source })?;
        Ok(Self { language, parser })
    }

    /// Возвращает язык, закреплённый за parser.
    pub const fn language(&self) -> Language {
        self.language
    }

    /// Разбирает новый вход, переиспользуя parser без переключения грамматики.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку при несовпадении языка или отсутствии дерева разбора.
    pub fn analyze(&mut self, input: &AnalysisInput) -> Result<AnalysisDelta, AnalysisError> {
        if input.language() != self.language {
            return Err(AnalysisError::LanguageMismatch {
                expected: self.language,
                actual: input.language(),
            });
        }
        let tree = self.parser.parse(input.source(), None).ok_or_else(|| {
            AnalysisError::ParseUnavailable {
                file: input.file().clone(),
            }
        })?;
        let extraction = extract::extract(input, tree.root_node());
        Ok(AnalysisDelta::from_extraction(input, extraction))
    }
}

impl fmt::Debug for Analyzer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Analyzer")
            .field("language", &self.language)
            .finish_non_exhaustive()
    }
}

/// Реестр анализаторов всех поддерживаемых языков.
#[derive(Debug)]
pub struct AnalyzerRegistry {
    analyzers: Vec<Analyzer>,
}

impl AnalyzerRegistry {
    /// Загружает шесть грамматик и создаёт независимый parser для каждой.
    ///
    /// # Errors
    ///
    /// Возвращает первую ошибку инициализации грамматики.
    pub fn new() -> Result<Self, AnalysisError> {
        let mut analyzers = Vec::with_capacity(Language::ALL.len());
        for language in Language::ALL {
            analyzers.push(Analyzer::new(language)?);
        }
        Ok(Self { analyzers })
    }

    /// Возвращает зарегистрированный анализатор без изменения его состояния.
    pub fn analyzer(&self, language: Language) -> Option<&Analyzer> {
        self.analyzers
            .iter()
            .find(|analyzer| analyzer.language() == language)
    }

    /// Возвращает языки в стабильном порядке [`Language::ALL`].
    pub fn languages(&self) -> impl Iterator<Item = Language> {
        self.analyzers.iter().map(Analyzer::language)
    }

    /// Выбирает анализатор по входу и возвращает revision-tagged delta.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку отсутствия анализатора или разбора входа.
    pub fn analyze(&mut self, input: &AnalysisInput) -> Result<AnalysisDelta, AnalysisError> {
        let language = input.language();
        let analyzer = self
            .analyzers
            .iter_mut()
            .find(|analyzer| analyzer.language() == language)
            .ok_or(AnalysisError::AnalyzerNotRegistered { language })?;
        analyzer.analyze(input)
    }
}
