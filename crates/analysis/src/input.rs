use codeview_model::{DocumentRevision, FileId};

use crate::Language;

#[derive(Debug, Clone)]
struct DocumentInput {
    file: FileId,
    revision: DocumentRevision,
    content: String,
}

impl DocumentInput {
    fn new(file: FileId, content: String) -> Self {
        let revision = DocumentRevision::from_content(content.as_bytes());
        Self {
            file,
            revision,
            content,
        }
    }
}

macro_rules! document_constructor {
    ($name:ident, $field:ident, $kind:ty) => {
        impl $name {
            #[doc = "Создаёт вход и вычисляет ревизию непосредственно из содержимого."]
            pub fn new(file: FileId, $field: $kind, content: String) -> Self {
                Self {
                    document: DocumentInput::new(file, content),
                    $field,
                }
            }
        }
    };
}

/// Полный вход анализа одной ревизии исходного документа.
#[derive(Debug, Clone)]
pub struct AnalysisInput {
    document: DocumentInput,
    language: Language,
}

document_constructor!(AnalysisInput, language, Language);

impl AnalysisInput {
    /// Возвращает анализируемый файл.
    pub const fn file(&self) -> &FileId {
        &self.document.file
    }

    /// Возвращает выбранную языковую грамматику.
    pub const fn language(&self) -> Language {
        self.language
    }

    /// Возвращает ревизию содержимого для отбрасывания устаревших результатов.
    pub const fn revision(&self) -> DocumentRevision {
        self.document.revision
    }

    /// Возвращает исходный текст без копирования.
    pub fn source(&self) -> &str {
        &self.document.content
    }
}

/// Тип файла конфигурации, влияющего на последующее разрешение зависимостей.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ProjectConfigKind {
    /// Проект C# в формате `.csproj`.
    CSharpProject,
    /// Manifest или workspace Rust в `Cargo.toml`.
    RustManifest,
    /// Описание Go module в `go.mod`.
    GoModule,
    /// Конфигурация Python-проекта, например `pyproject.toml`.
    PythonManifest,
    /// Конфигурация TypeScript в `tsconfig.json`.
    TypeScriptConfig,
    /// Конфигурация JavaScript в `jsconfig.json`.
    JavaScriptConfig,
    /// Manifest пакета в `package.json`.
    NpmPackage,
}

/// Типизированный вход resolver для одной ревизии project configuration.
#[derive(Debug, Clone)]
pub struct ProjectConfigInput {
    document: DocumentInput,
    kind: ProjectConfigKind,
}

document_constructor!(ProjectConfigInput, kind, ProjectConfigKind);

impl ProjectConfigInput {
    /// Возвращает файл конфигурации.
    pub const fn file(&self) -> &FileId {
        &self.document.file
    }

    /// Возвращает тип конфигурации без вывода из нестрогого имени файла.
    pub const fn kind(&self) -> ProjectConfigKind {
        self.kind
    }

    /// Возвращает ревизию конфигурации для cache keys и инвалидации.
    pub const fn revision(&self) -> DocumentRevision {
        self.document.revision
    }

    /// Возвращает содержимое конфигурации без копирования.
    pub fn content(&self) -> &str {
        &self.document.content
    }
}
