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
    dotnet: Option<PathBuf>,
}

impl LaunchProfile {
    /// Создаёт пользовательский профиль запуска.
    ///
    /// # Errors
    ///
    /// Отклоняет пустые имена и относительные пути.
    pub fn new(
        language: Language,
        program: PathBuf,
        arguments: Vec<String>,
    ) -> Result<Self, LspError> {
        if program.as_os_str().is_empty() {
            return Err(LspError::EmptyProgram);
        }
        if !program.is_absolute() && program.file_name() != Some(program.as_os_str()) {
            return Err(LspError::RelativeProgram);
        }
        Ok(Self {
            language,
            program,
            arguments: arguments.into_boxed_slice(),
            standard: false,
            dotnet: None,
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
            dotnet: None,
            arguments: arguments
                .iter()
                .map(|argument| (*argument).to_owned())
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        }
    }

    /// Выбирает конкретную программу со стандартными аргументами языка.
    ///
    /// # Errors
    ///
    /// Принимает только имя команды или абсолютный путь.
    pub fn local(language: Language, program: PathBuf) -> Result<Self, LspError> {
        let arguments = Self::standard(language).arguments.into_vec();
        Self::new(language, program, arguments)
    }

    /// Задаёт выбранный пользователем dotnet для этого профиля C#.
    #[must_use]
    pub fn with_dotnet(mut self, dotnet: Option<PathBuf>) -> Self {
        if self.language == Language::CSharp {
            self.dotnet = dotnet;
        }
        self
    }

    pub(crate) async fn environment(
        &self,
    ) -> Result<(std::ffi::OsString, Option<PathBuf>), LspError> {
        let selected = self.dotnet.as_deref();
        let preferred = if self.language == Language::Rust
            && self.program.ends_with("toolchain/bin/rust-analyzer")
        {
            self.program.parent()
        } else {
            selected.and_then(Path::parent)
        };
        let path = crate::server_path(preferred).await;
        if self.language != Language::CSharp || !self.program.ends_with("csharp-ls") {
            return Ok((path, None));
        }
        let host = dotnet_host(&path, selected).await?;
        let root = tokio::fs::canonicalize(host)
            .await
            .map_err(|_| LspError::MissingDotnet)?;
        Ok((path, root.parent().map(Path::to_owned)))
    }

    /// Находит программу без запуска и без раскрытия символических ссылок.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку, если программа отсутствует или не исполняется.
    pub async fn verify(&self) -> Result<PathBuf, LspError> {
        self.discover()
            .await
            .ok_or(LspError::NotInstalled(self.language))
    }

    pub(crate) async fn resolve(&mut self) -> Result<(), LspError> {
        self.program = self.verify().await?;
        self.standard = false;
        Ok(())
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

    async fn discover(&self) -> Option<PathBuf> {
        if self.program.is_absolute() {
            return executable(&self.program).await;
        }
        let path = crate::server_path(None).await;
        if self.standard && self.language == Language::Python {
            return python_server(&path, &self.program).await;
        }
        find_in_path(&path, &self.program).await
    }
}

async fn find_in_path(path: &std::ffi::OsStr, program: &Path) -> Option<PathBuf> {
    for directory in std::env::split_paths(path).filter(|dir| dir.is_absolute()) {
        if let Some(found) = executable(&directory.join(program)).await {
            return Some(found);
        }
    }
    None
}

/// Ищет dotnet для csharp-ls и установки инструментов `NuGet`.
///
/// # Errors
/// Явно выбранный путь не заменяется другим SDK при ошибке.
pub async fn dotnet_host(
    path: &std::ffi::OsStr,
    selected: Option<&Path>,
) -> Result<PathBuf, LspError> {
    match selected {
        Some(file) if file.is_absolute() && file.ends_with("dotnet") => executable(file).await,
        Some(_) => None,
        None => find_in_path(path, Path::new("dotnet")).await,
    }
    .ok_or(LspError::MissingDotnet)
}

async fn python_server(path: &std::ffi::OsStr, program: &Path) -> Option<PathBuf> {
    if let Some(custom) = std::env::var_os("CODEVIEW_PYRIGHT_LANGSERVER") {
        return configured_python_server(Path::new(&custom)).await;
    }
    let based = Path::new("basedpyright-langserver");
    for name in [program, based] {
        if let Some(found) = find_in_path(path, name).await {
            return Some(found);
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

    let Ok(metadata) = tokio::fs::metadata(path).await else {
        return None;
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

pub(super) fn standard_profiles() -> HashMap<Language, LaunchProfile> {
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

    #[cfg(unix)]
    #[tokio::test]
    async fn lookup_ignores_relative_path_entries() -> std::io::Result<()> {
        // Arrange: путь ведёт к существующей программе через текущий каталог.
        let current = std::env::current_dir()?;
        let relative: PathBuf = current.ancestors().map(|_| "..").collect();
        let bin = relative.join("bin");
        let program = Path::new("sh");
        assert!(bin.join(program).is_file());

        // Act: PATH не содержит абсолютных каталогов.
        let resolved = find_in_path(bin.as_os_str(), program).await;

        // Assert: клиент не должен искать сервер относительно cwd.
        assert_eq!(resolved, None);
        Ok(())
    }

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
