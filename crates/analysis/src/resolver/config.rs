use codeview_source::SourceFile;

use super::{cargo::Manifest, ecma::EcmaConfig, go, python};

#[derive(Debug)]
pub(super) enum Config {
    Rust(Manifest),
    Go(String),
    Python(python::PythonConfig),
    Ecma(EcmaConfig),
}

impl Config {
    pub(super) fn read(file: &SourceFile) -> Option<Self> {
        let name = file.metadata().id().path().as_str().rsplit('/').next()?;
        let Ok(text) = std::str::from_utf8(file.content()) else {
            return None;
        };
        match name {
            "Cargo.toml" => Some(Self::Rust(Manifest::parse(text))),
            "go.mod" => go::module_name(text).map(|name| Self::Go(name.to_owned())),
            "pyproject.toml" => Some(Self::Python(python::PythonConfig::parse(text))),
            "tsconfig.json" | "jsconfig.json" => Some(Self::Ecma(EcmaConfig::parse(text))),
            _ => None,
        }
    }
}
