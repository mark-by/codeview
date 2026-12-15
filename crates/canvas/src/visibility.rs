use std::collections::BTreeMap;

use codeview_model::RootId;

use crate::CanvasVisibility;

/// Исключения видимости, разделённые по стабильным идентификаторам корней.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceVisibility {
    roots: BTreeMap<RootId, CanvasVisibility>,
}

impl WorkspaceVisibility {
    /// Заменяет исключения одного корня, не меняя остальные.
    pub fn insert(&mut self, root: RootId, visibility: CanvasVisibility) {
        self.roots.insert(root, visibility);
    }

    /// Возвращает исключения указанного корня.
    pub fn get(&self, root: RootId) -> Option<&CanvasVisibility> {
        self.roots.get(&root)
    }

    /// Проверяет относительный путь только внутри его корня.
    pub fn hides(&self, root: RootId, path: &str) -> bool {
        self.get(root)
            .is_some_and(|visibility| visibility.hides(path))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use codeview_model::RelativePath;

    use super::*;

    #[test]
    fn identical_paths_are_hidden_only_in_their_own_root() {
        let first = RootId::new();
        let second = RootId::new();
        let hidden = BTreeSet::from([RelativePath::new("src/lib.rs").expect("путь")]);
        let mut visibility = WorkspaceVisibility::default();
        visibility.insert(first, CanvasVisibility::new(&hidden, false));
        visibility.insert(second, CanvasVisibility::default());

        assert!(visibility.hides(first, "src/lib.rs"));
        assert!(!visibility.hides(second, "src/lib.rs"));
        assert!(!visibility.hides(RootId::new(), "src/lib.rs"));
    }
}
