use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use crate::{Language, LspError};

/// Команда локально установленного language server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchProfile {
    language: Language,
    program: PathBuf,
    arguments: Box<[String]>,
}

impl LaunchProfile {
    /// Создаёт пользовательский профиль запуска.
    ///
    /// # Errors
    ///
    /// Возвращает [`LspError::EmptyProgram`] для пустого пути программы.
    pub fn new(
        language: Language,
        program: PathBuf,
        arguments: Vec<String>,
    ) -> Result<Self, LspError> {
        if program.as_os_str().is_empty() {
            return Err(LspError::EmptyProgram);
        }
        Ok(Self {
            language,
            program,
            arguments: arguments.into_boxed_slice(),
        })
    }

    /// Возвращает стандартный локальный сервер языка MVP-0.
    pub fn standard(language: Language) -> Self {
        let (program, arguments): (&str, &[&str]) = match language {
            Language::CSharp => ("csharp-ls", &[]),
            Language::Rust => ("rust-analyzer", &[]),
            Language::Go => ("gopls", &[]),
            Language::Python => ("pyright-langserver", &["--stdio"]),
            Language::TypeScript | Language::JavaScript => {
                ("typescript-language-server", &["--stdio"])
            }
        };
        Self {
            language,
            program: PathBuf::from(program),
            arguments: arguments
                .iter()
                .map(|argument| (*argument).to_owned())
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        }
    }

    /// Возвращает язык, обслуживаемый профилем.
    pub const fn language(&self) -> Language {
        self.language
    }

    /// Возвращает имя или путь исполняемого файла.
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Возвращает аргументы командной строки.
    pub fn arguments(&self) -> &[String] {
        &self.arguments
    }

    pub(crate) async fn discover(&self) -> Option<PathBuf> {
        if self.program.components().count() != 1 {
            return executable(&self.program).await;
        }
        let path = std::env::var_os("PATH")?;
        for directory in std::env::split_paths(&path) {
            let candidate = directory.join(&self.program);
            if let Some(found) = executable(&candidate).await {
                return Some(found);
            }
        }
        None
    }
}

#[cfg(unix)]
async fn executable(path: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;

    let metadata = match tokio::fs::metadata(path).await {
        Ok(metadata) => metadata,
        Err(_) => return None,
    };
    if !metadata.is_file() || metadata.permissions().mode() & 0o111 == 0 {
        return None;
    }
    Some(path.to_path_buf())
}

#[cfg(not(unix))]
async fn executable(path: &Path) -> Option<PathBuf> {
    tokio::fs::metadata(path)
        .await
        .ok()
        .filter(|metadata| metadata.is_file())
        .map(|_| path.to_path_buf())
}

pub(crate) fn standard_profiles() -> HashMap<Language, LaunchProfile> {
    [
        Language::CSharp,
        Language::Rust,
        Language::Go,
        Language::Python,
        Language::TypeScript,
        Language::JavaScript,
    ]
    .into_iter()
    .map(|language| (language, LaunchProfile::standard(language)))
    .collect()
}
