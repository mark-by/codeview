use std::collections::BTreeMap;

use super::syntax::{Value, assignment, fields, records};

#[derive(Debug, Default)]
pub(in crate::pipeline::resolver) struct Manifest {
    pub(super) name: Option<String>,
    pub(super) workspace_path: Option<String>,
    pub(super) lib_path: Option<String>,
    pub(super) lib_name: Option<String>,
    pub(super) workspace: bool,
    pub(super) dependencies: BTreeMap<String, Dependency>,
    pub(super) workspace_dependencies: BTreeMap<String, Dependency>,
}

#[derive(Debug, Default)]
pub(super) struct Dependency {
    pub(super) path: Option<String>,
    pub(super) package: Option<String>,
    pub(super) workspace: bool,
}

impl Manifest {
    pub(in crate::pipeline::resolver) fn parse(text: &str) -> Self {
        let mut manifest = Self::default();
        let mut section = Vec::new();
        for record in records(text) {
            if let Some(header) = record.strip_prefix('[') {
                section = header
                    .strip_suffix(']')
                    .and_then(fields)
                    .unwrap_or_default();
                manifest.workspace |= section.first().is_some_and(|key| key == "workspace");
                continue;
            }
            let Some((key, raw)) = assignment(record) else {
                continue;
            };
            let Some(key) = fields(key) else { continue };
            let mut field = section.clone();
            field.extend(key);
            manifest.apply(&field, Value::read(raw));
        }
        manifest
    }

    fn apply(&mut self, field: &[String], value: Value<'_>) {
        let parts: Vec<_> = field.iter().map(String::as_str).collect();
        match parts.as_slice() {
            ["package", "name"] => self.name = value.string(),
            ["package", "workspace"] => self.workspace_path = value.string(),
            ["lib", "path"] => self.lib_path = value.string(),
            ["lib", "name"] => self.lib_name = value.string(),
            ["dependencies", key, tail @ ..] => {
                apply_dependency(&mut self.dependencies, key, (tail, value));
            }
            ["workspace", "dependencies", key, tail @ ..] => {
                self.workspace = true;
                apply_dependency(&mut self.workspace_dependencies, key, (tail, value));
            }
            _ => {}
        }
    }
}

fn apply_dependency(
    entries: &mut BTreeMap<String, Dependency>,
    key: &str,
    (tail, value): (&[&str], Value<'_>),
) {
    let entry = entries.entry(key.to_owned()).or_default();
    if let ([], Value::Inline(table)) = (tail, value) {
        for (field, value) in super::syntax::entries(table) {
            entry.apply(&[field.as_str()], value);
        }
    } else {
        entry.apply(tail, value);
    }
}

impl Dependency {
    fn apply(&mut self, tail: &[&str], value: Value<'_>) {
        match tail {
            ["path"] => self.path = value.string(),
            ["package"] => self.package = value.string(),
            ["workspace"] => self.workspace = matches!(value, Value::True),
            _ => (),
        }
    }
}
