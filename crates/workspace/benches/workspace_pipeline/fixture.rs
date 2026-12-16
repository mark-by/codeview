use std::{fmt::Write as _, fs, path::Path};

use crate::{BenchResult, invalid};

const GO_MODULE: &str = "example.com/bench";
const GO_MANIFEST: &str = "src/go/go.mod";

#[derive(Clone, Copy)]
pub(super) struct Scale {
    pub(super) files: usize,
    pub(super) lines_per_file: usize,
    pub(super) edges_per_file: usize,
}

impl Scale {
    pub(super) const fn mandatory() -> Self {
        Self {
            files: 10_000,
            lines_per_file: 100,
            edges_per_file: 10,
        }
    }

    pub(super) fn expected_total(self, per_file: usize) -> BenchResult<usize> {
        self.files
            .checked_mul(per_file)
            .ok_or_else(|| invalid("ожидаемый счётчик fixture переполнен"))
    }

    pub(super) fn groups(self) -> impl Iterator<Item = (Language, usize)> {
        const GROUPS: usize = Language::ALL.len();
        let base = self.files / GROUPS;
        let remainder = self.files % GROUPS;
        Language::ALL
            .into_iter()
            .enumerate()
            .map(move |(index, language)| {
                (
                    language,
                    base.saturating_add(usize::from(index < remainder)),
                )
            })
    }
}

#[derive(Debug)]
pub(super) struct Audit {
    pub(super) source_files: usize,
    pub(super) source_lines: usize,
    pub(super) manifests: usize,
}

#[derive(Clone, Copy)]
pub(super) enum Language {
    CSharp,
    Rust,
    Go,
    Python,
    TypeScript,
    JavaScript,
}

impl Language {
    const ALL: [Self; 6] = [
        Self::CSharp,
        Self::Rust,
        Self::Go,
        Self::Python,
        Self::TypeScript,
        Self::JavaScript,
    ];

    const fn metadata(self) -> (&'static str, &'static str) {
        match self {
            Self::CSharp => ("csharp", "cs"),
            Self::Rust => ("", "rs"),
            Self::Go => ("go", "go"),
            Self::Python => ("python", "py"),
            Self::TypeScript => ("ts", "ts"),
            Self::JavaScript => ("js", "js"),
        }
    }

    fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        Self::ALL
            .into_iter()
            .find(|language| language.metadata().1 == extension)
    }

    pub(super) fn relative_path(self, index: usize) -> String {
        match self {
            Self::Go => format!("src/go/file{index:05}/file_{index:05}.go"),
            Self::Rust => format!("src/file_{index:05}.rs"),
            Self::CSharp | Self::Python | Self::TypeScript | Self::JavaScript => {
                let (folder, extension) = self.metadata();
                format!("src/{folder}/file_{index:05}.{extension}")
            }
        }
    }

    fn dependency(self, target: usize) -> String {
        match self {
            Self::CSharp => format!("using Bench.CSharp.File{target:05};"),
            Self::Rust => format!("use crate::file_{target:05}::*;"),
            Self::Go => format!("import _ \"{GO_MODULE}/file{target:05}\""),
            Self::Python => format!("from .file_{target:05} import value"),
            Self::TypeScript | Self::JavaScript => {
                format!("import './file_{target:05}.js';")
            }
        }
    }

    const fn header(self) -> Option<&'static str> {
        match self {
            Self::Go => Some("package bench"),
            Self::CSharp | Self::Rust | Self::Python | Self::TypeScript | Self::JavaScript => None,
        }
    }

    fn declaration(self, index: usize) -> String {
        match self {
            Self::CSharp => format!(
                "namespace Bench.CSharp.File{index:05};\npublic class Holder {{ public int Value => 0; }}"
            ),
            Self::Rust => "pub struct Holder;".to_owned(),
            Self::Go => "var Value = 0".to_owned(),
            Self::Python => "value = 0".to_owned(),
            Self::TypeScript => "export const value: number = 0;".to_owned(),
            Self::JavaScript => "export const value = 0;".to_owned(),
        }
    }

    const fn comment(self) -> &'static str {
        match self {
            Self::Python => "#",
            Self::CSharp | Self::Rust | Self::Go | Self::TypeScript | Self::JavaScript => "//",
        }
    }
}

pub(super) fn generate(root: &Path, scale: Scale) -> BenchResult<Audit> {
    fs::create_dir_all(root.join("src/go"))?;
    fs::write(root.join(GO_MANIFEST), format!("module {GO_MODULE}\n"))?;
    for (language, count) in scale.groups() {
        if count <= scale.edges_per_file {
            return Err(invalid(
                "языковая группа слишком мала для уникальных связей без петель",
            ));
        }
        for index in 0..count {
            let relative = language.relative_path(index);
            let absolute = root.join(relative);
            let parent = absolute
                .parent()
                .ok_or_else(|| invalid("сгенерированный путь не имеет родителя"))?;
            fs::create_dir_all(parent)?;
            fs::write(
                &absolute,
                render(
                    language,
                    RenderInput {
                        index,
                        count,
                        scale,
                    },
                )?,
            )?;
        }
    }
    audit(root, scale)
}

#[derive(Clone, Copy)]
struct RenderInput {
    index: usize,
    count: usize,
    scale: Scale,
}

fn render(language: Language, input: RenderInput) -> BenchResult<String> {
    let RenderInput {
        index,
        count,
        scale,
    } = input;
    let mut content = String::with_capacity(scale.lines_per_file.saturating_mul(48));
    if let Some(header) = language.header() {
        writeln!(content, "{header}")?;
    }
    for edge in 0..scale.edges_per_file {
        let target = dependency_target(index, edge, count)?;
        writeln!(content, "{}", language.dependency(target))?;
    }
    writeln!(content, "{}", language.declaration(index))?;
    let written = content.lines().count();
    let filler = scale
        .lines_per_file
        .checked_sub(written)
        .ok_or_else(|| invalid("lines_per_file меньше обязательного заголовка"))?;
    for line in 0..filler {
        writeln!(content, "{} filler {line:03}", language.comment())?;
    }
    Ok(content)
}

pub(super) fn dependency_target(index: usize, edge: usize, count: usize) -> BenchResult<usize> {
    index
        .checked_add(edge)
        .and_then(|value| value.checked_add(1))
        .ok_or_else(|| invalid("индекс зависимости переполнен"))?
        .checked_rem(count)
        .ok_or_else(|| invalid("языковая группа не должна быть пустой"))
}

fn audit(root: &Path, scale: Scale) -> BenchResult<Audit> {
    let mut audit = Audit {
        source_files: 0,
        source_lines: 0,
        manifests: 0,
    };
    visit(root, root, &mut audit)?;
    let expected = Audit {
        source_files: scale.files,
        source_lines: scale.expected_total(scale.lines_per_file)?,
        manifests: 1,
    };
    if audit.source_files != expected.source_files
        || audit.source_lines != expected.source_lines
        || audit.manifests != expected.manifests
    {
        return Err(invalid(format!(
            "audit не совпал: actual={audit:?}, expected={expected:?}"
        )));
    }
    Ok(audit)
}

fn visit(root: &Path, directory: &Path, audit: &mut Audit) -> BenchResult<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            visit(root, &path, audit)?;
        } else if Language::from_path(&path).is_some() {
            let content = fs::read_to_string(path)?;
            audit.source_files = checked_count(audit.source_files, 1)?;
            audit.source_lines = checked_count(audit.source_lines, content.lines().count())?;
        } else if path.strip_prefix(root)? == Path::new(GO_MANIFEST) {
            audit.manifests = checked_count(audit.manifests, 1)?;
        } else {
            return Err(invalid(format!(
                "неожиданный файл fixture: {}",
                path.display()
            )));
        }
    }
    Ok(())
}

pub(super) fn checked_count(current: usize, added: usize) -> BenchResult<usize> {
    current
        .checked_add(added)
        .ok_or_else(|| invalid("Переполнение счётчика fixture"))
}
