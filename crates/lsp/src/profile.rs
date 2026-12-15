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
    standard: bool,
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
            standard: false,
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
            standard: true,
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
        let path = std::env::var_os("PATH");
        if self.standard && self.language == Language::Python {
            return python_server(path.as_deref(), &self.program).await;
        }
        find_in_path(&path?, &self.program).await
    }
}

async fn find_in_path(path: &std::ffi::OsStr, program: &Path) -> Option<PathBuf> {
    for directory in std::env::split_paths(path) {
        if let Some(found) = executable(&directory.join(program)).await {
            return Some(found);
        }
    }
    None
}

async fn python_server(path: Option<&std::ffi::OsStr>, program: &Path) -> Option<PathBuf> {
    if let Some(custom) = std::env::var_os("CODEVIEW_PYRIGHT_LANGSERVER") {
        return configured_python_server(Path::new(&custom)).await;
    }
    let based = Path::new("basedpyright-langserver");
    if let Some(path) = path {
        for name in [program, based] {
            if let Some(found) = find_in_path(path, name).await {
                return Some(found);
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let bin =
            home.join("Library/Application Support/Zed/languages/basedpyright/node_modules/.bin");
        return executable(&bin.join(based)).await;
    }
    #[cfg(not(target_os = "macos"))]
    None
}

async fn configured_python_server(custom: &Path) -> Option<PathBuf> {
    if !custom.is_absolute() {
        return None;
    }
    executable(custom).await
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn python_override_requires_an_absolute_executable() -> std::io::Result<()> {
        let executable = std::env::current_exe()?;
        assert_eq!(
            configured_python_server(&executable).await.as_ref(),
            Some(&executable)
        );
        assert!(
            configured_python_server(Path::new("./pyright-langserver"))
                .await
                .is_none()
        );
        Ok(())
    }
}
