/// Язык исходного файла, поддерживаемый статическим анализом MVP-0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Language {
    /// C#.
    CSharp,
    /// Rust.
    Rust,
    /// Go.
    Go,
    /// Python.
    Python,
    /// TypeScript без TSX-грамматики.
    TypeScript,
    /// JavaScript.
    JavaScript,
    /// TypeScript с JSX-грамматикой.
    Tsx,
    /// Markdown.
    Markdown,
    /// Shell-скрипты с грамматикой Bash.
    Shell,
    /// HTML-документы.
    Html,
    /// Конфигурация проекта TypeScript или JavaScript в формате JSONC.
    EcmaConfig,
}

impl Language {
    /// Все языки, для которых реестр создаёт анализаторы.
    pub const ALL: [Self; 11] = [
        Self::CSharp,
        Self::Rust,
        Self::Go,
        Self::Python,
        Self::TypeScript,
        Self::JavaScript,
        Self::Tsx,
        Self::Markdown,
        Self::Shell,
        Self::Html,
        Self::EcmaConfig,
    ];

    pub(crate) fn grammar(self) -> Option<tree_sitter::Language> {
        Some(match self {
            Self::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
            Self::Rust => tree_sitter_rust::LANGUAGE.into(),
            Self::Go => tree_sitter_go::LANGUAGE.into(),
            Self::Python => tree_sitter_python::LANGUAGE.into(),
            Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Self::JavaScript | Self::EcmaConfig => tree_sitter_javascript::LANGUAGE.into(),
            Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Self::Shell => tree_sitter_bash::LANGUAGE.into(),
            Self::Html => tree_sitter_html::LANGUAGE.into(),
            Self::Markdown => return None,
        })
    }
}
