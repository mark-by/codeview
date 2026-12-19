use std::{borrow::Cow, collections::BTreeMap, path::Path};

use codeview_model::{FileId, RelativePath, RootId};

use super::{SearchIndex, normalize_query};

#[derive(Debug, Default)]
pub(super) struct RootNames(BTreeMap<RootId, String>);

impl RootNames {
    pub(super) fn new<'a>(roots: impl IntoIterator<Item = (RootId, &'a Path)>) -> Self {
        let roots: Vec<_> = roots.into_iter().collect();
        let mut names = BTreeMap::new();
        for &(id, path) in &roots {
            let name = path.file_name().unwrap_or(path.as_os_str());
            let duplicate = roots
                .iter()
                .any(|&(other, dir)| other != id && dir.file_name() == Some(name));
            let label = if duplicate { path.as_os_str() } else { name };
            names.insert(id, label.to_string_lossy().into_owned());
        }
        Self(names)
    }

    fn qualify<'a>(&self, root: RootId, path: &'a RelativePath) -> Cow<'a, str> {
        let relative = path.as_str();
        if self.0.len() > 1
            && let Some(name) = self.0.get(&root)
        {
            return Cow::Owned(format!("{}/{relative}", name.trim_end_matches('/')));
        }
        Cow::Borrowed(relative)
    }

    pub(super) fn normalized<'a>(&self, root: RootId, path: &'a RelativePath) -> Cow<'a, str> {
        let qualified = self.qualify(root, path);
        if qualified.chars().any(|ch| {
            if ch.is_ascii() {
                ch == '\\' || ch.is_ascii_uppercase()
            } else {
                ch.to_lowercase().ne([ch])
            }
        }) {
            Cow::Owned(normalize_query(&qualified))
        } else {
            qualified
        }
    }
}

impl SearchIndex {
    /// Имя корня для быстрого поиска. Одноимённые каталоги различаются полным путём.
    pub fn root_name(&self, root: RootId) -> Option<&str> {
        self.roots.0.get(&root).map(String::as_str)
    }

    /// Определяет, нужно ли различать одинаковые относительные пути.
    pub fn has_multiple_roots(&self) -> bool {
        self.roots.0.len() > 1
    }

    /// Путь для подписей и масок поиска с сохранением регистра.
    pub fn display_path<'a>(&self, file: &'a FileId) -> Cow<'a, str> {
        self.roots.qualify(file.root(), file.path())
    }
}
