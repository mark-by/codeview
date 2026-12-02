mod options;

use codeview_model::{DependencyTarget, FileId};

use crate::{Language, UnresolvedReference};

use super::{Lookup, config::Config, path, target};

pub(super) use options::EcmaConfig;

pub(super) fn resolve(
    lookup: &mut Lookup<'_>,
    language: Language,
    reference: UnresolvedReference<'_>,
) -> Vec<DependencyTarget> {
    let specifier = reference.specifier();
    let directory = path::parent(reference.source().path().as_str());
    if matches!(specifier, "." | "..")
        || specifier.starts_with("./")
        || specifier.starts_with("../")
    {
        return target(path::join(directory, specifier).and_then(|path| probe(lookup, &path)));
    }
    if specifier.starts_with('/') || specifier.starts_with('#') {
        return Vec::new();
    }
    if specifier.starts_with("node:") {
        return vec![DependencyTarget::External];
    }
    if let Some(config) = nearest_config(lookup, language, directory) {
        return configured(lookup, specifier, config);
    }
    vec![DependencyTarget::External]
}

fn configured(
    lookup: &mut Lookup<'_>,
    specifier: &str,
    (directory, config): (&str, &EcmaConfig),
) -> Vec<DependencyTarget> {
    let Some(base) = path::join(directory, config.base_url.as_deref().unwrap_or(".")) else {
        return Vec::new();
    };
    if let Some((alternatives, suffix)) = config.alias(specifier) {
        return target(alternatives.iter().find_map(|pattern| {
            let path = path::join(&base, &pattern.replace('*', suffix))?;
            probe(lookup, &path)
        }));
    }
    if config.base_url.is_some() {
        if let Some(file) = path::join(&base, specifier).and_then(|path| probe(lookup, &path)) {
            return target(Some(file));
        }
    }
    vec![DependencyTarget::External]
}

fn nearest_config<'a, 'b>(
    lookup: &mut Lookup<'a>,
    language: Language,
    directory: &'b str,
) -> Option<(&'b str, &'a EcmaConfig)> {
    let names = if language == Language::JavaScript {
        ["jsconfig.json", "tsconfig.json"]
    } else {
        ["tsconfig.json", "jsconfig.json"]
    };
    for candidate in path::ancestors(directory) {
        for name in names {
            if let Some(Config::Ecma(config)) = lookup.config(&path::join(candidate, name)?) {
                return Some((candidate, config));
            }
        }
    }
    None
}

fn probe(lookup: &mut Lookup<'_>, path: &str) -> Option<FileId> {
    let filename = path.rsplit('/').next().unwrap_or(path);
    if let Some((_, extension)) = filename.rsplit_once('.') {
        let substitutes: &[&str] = match extension {
            "js" => &["ts", "tsx", "d.ts"],
            "jsx" => &["tsx", "ts", "d.ts"],
            "mjs" => &["mts", "d.mts"],
            "cjs" => &["cts", "d.cts"],
            _ => &[],
        };
        let (stem, _) = path.rsplit_once('.')?;
        return with_extensions(lookup, stem, substitutes)
            .or_else(|| lookup.file(path))
            .or_else(|| extensionless(lookup, path));
    }
    lookup.file(path).or_else(|| extensionless(lookup, path))
}

fn extensionless(lookup: &mut Lookup<'_>, path: &str) -> Option<FileId> {
    const EXTENSIONS: &[&str] = &["ts", "tsx", "d.ts", "js", "jsx", "mts", "cts", "mjs", "cjs"];
    if !path.is_empty() {
        if let Some(file) = with_extensions(lookup, path, EXTENSIONS) {
            return Some(file);
        }
    }
    with_extensions(lookup, &super::path::join(path, "index")?, EXTENSIONS)
}

fn with_extensions(lookup: &mut Lookup<'_>, stem: &str, extensions: &[&str]) -> Option<FileId> {
    extensions
        .iter()
        .find_map(|ext| lookup.file(&format!("{stem}.{ext}")))
}
