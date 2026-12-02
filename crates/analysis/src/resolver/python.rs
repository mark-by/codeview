use std::collections::BTreeSet;

use codeview_model::{DependencyTarget, FileId};

use crate::{AnalysisDelta, UnresolvedReference};

use super::{Lookup, config::Config, path};

#[derive(Debug, Default)]
pub(super) struct PythonConfig {
    packages: BTreeSet<String>,
}

impl PythonConfig {
    pub(super) fn parse(text: &str) -> Self {
        let block = text
            .lines()
            .skip_while(|line| line.trim() != "[project]")
            .skip(1)
            .take_while(|line| !line.trim_start().starts_with('['))
            .map(|line| line.split('#').next().unwrap_or(line))
            .skip_while(|line| {
                line.split_once('=')
                    .is_none_or(|(key, _)| key.trim() != "dependencies")
            })
            .collect::<Vec<_>>()
            .join("\n");
        let packages = block
            .split_once('=')
            .and_then(|(_, value)| value.trim_start().strip_prefix('['))
            .into_iter()
            .flat_map(requirements)
            .collect();
        Self { packages }
    }
}

fn requirements(mut array: &str) -> impl Iterator<Item = String> + '_ {
    std::iter::from_fn(move || {
        let item = array.trim_start();
        let delimiter = item.chars().next().filter(|ch| matches!(ch, '\'' | '"'))?;
        let (requirement, rest) = item.strip_prefix(delimiter)?.split_once(delimiter)?;
        array = rest.trim_start().strip_prefix(',').unwrap_or("");
        let end = requirement
            .find(|ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch, '_' | '-' | '.'))
            .unwrap_or(requirement.len());
        Some(
            requirement
                .get(..end)?
                .to_ascii_lowercase()
                .replace(['-', '.'], "_"),
        )
    })
}
pub(super) fn resolve(
    lookup: &mut Lookup<'_>,
    delta: &AnalysisDelta,
    reference: UnresolvedReference<'_>,
) -> Vec<DependencyTarget> {
    let specifier = reference.specifier();
    let directory = path::parent(reference.source().path().as_str());
    let unprefixed = specifier.trim_start_matches('.');
    let module = unprefixed.replace('.', "/");
    let members = delta.python_members(reference.range());
    if specifier != unprefixed {
        let levels = specifier.len().saturating_sub(unprefixed.len());
        let Some(base) = path::ancestors(directory).nth(levels.saturating_sub(1)) else {
            return Vec::new();
        };
        return lookup_module(lookup, path::join(base, &module), members);
    }
    let mut external = false;
    let import_name = unprefixed.split('.').next().unwrap_or(unprefixed);
    for ancestor in path::ancestors(directory) {
        let Some(manifest) = path::join(ancestor, "pyproject.toml") else {
            continue;
        };
        if let Some(Config::Python(config)) = lookup.config(&manifest) {
            external |= config.packages.contains(import_name);
            let Some(src) = path::join(ancestor, "src") else {
                continue;
            };
            for base in [src.as_str(), ancestor] {
                let result = lookup_module(lookup, path::join(base, &module), members);
                if !result.is_empty() {
                    return result;
                }
            }
            break;
        }
    }
    let result = lookup_module(lookup, Some(module), members);
    if !result.is_empty() {
        return result;
    }
    if external || stdlib(import_name) {
        vec![DependencyTarget::External]
    } else {
        Vec::new()
    }
}

fn lookup_module(
    lookup: &mut Lookup<'_>,
    location: Option<String>,
    members: &[String],
) -> Vec<DependencyTarget> {
    let Some(location) = location else {
        return Vec::new();
    };
    let Some(init_path) = path::join(&location, "__init__.py") else {
        return Vec::new();
    };
    let init = lookup.file(&init_path);
    if init.is_none() && !location.is_empty() {
        if let Some(file) = lookup.file(&format!("{location}.py")) {
            return vec![DependencyTarget::Resolved(file)];
        }
    }
    let mut targets: BTreeSet<FileId> = BTreeSet::new();
    if members.is_empty() {
        targets.extend(init);
    } else {
        for member in members {
            let nested = member.replace('.', "/");
            let Some(member_path) = path::join(&location, &nested) else {
                continue;
            };
            let Some(member_init) = path::join(&member_path, "__init__.py") else {
                continue;
            };
            let file = lookup
                .file(&member_init)
                .or_else(|| lookup.file(&format!("{member_path}.py")));
            targets.extend(file.or_else(|| init.clone()));
        }
    }
    targets
        .into_iter()
        .map(DependencyTarget::Resolved)
        .collect()
}

fn stdlib(name: &str) -> bool {
    matches!(
        name,
        "__future__"
            | "abc"
            | "argparse"
            | "array"
            | "ast"
            | "asyncio"
            | "base64"
            | "bisect"
            | "builtins"
            | "calendar"
            | "collections"
            | "concurrent"
            | "contextlib"
            | "copy"
            | "csv"
            | "dataclasses"
            | "datetime"
            | "decimal"
            | "enum"
            | "functools"
            | "glob"
            | "gzip"
            | "hashlib"
            | "heapq"
            | "hmac"
            | "html"
            | "http"
            | "importlib"
            | "inspect"
            | "io"
            | "ipaddress"
            | "itertools"
            | "json"
            | "logging"
            | "math"
            | "multiprocessing"
            | "operator"
            | "os"
            | "pathlib"
            | "pickle"
            | "platform"
            | "queue"
            | "random"
            | "re"
            | "secrets"
            | "shlex"
            | "shutil"
            | "signal"
            | "socket"
            | "sqlite3"
            | "ssl"
            | "statistics"
            | "string"
            | "struct"
            | "subprocess"
            | "sys"
            | "tempfile"
            | "threading"
            | "time"
            | "tomllib"
            | "traceback"
            | "types"
            | "typing"
            | "unittest"
            | "urllib"
            | "uuid"
            | "warnings"
            | "weakref"
            | "xml"
            | "zipfile"
    )
}
