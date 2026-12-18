use std::sync::Arc;

use crate::app::file_tree::{FileTree, Tree};
use codeview_model::RelativePath;
use codeview_persistence::FileTreeState;
use gpui_kit::base::CheckboxState;

fn project() -> Tree {
    let paths = [
        "z.md",
        "src/inner/run.rs",
        "src/lib.rs",
        "src2/main.ts",
        "src/a.txt",
    ];
    Tree::new(
        paths
            .into_iter()
            .map(|name| RelativePath::new(name).expect("путь")),
    )
}

#[test]
fn folders_come_first_and_disclosure_does_not_change_visibility() {
    let tree = project();
    let mut state = FileTreeState::default();
    assert_eq!(tree.labels(&state, ""), ["src", "src2", "z.md"]);
    assert_eq!(tree.excluded(&state), [] as [&str; 0]);
    state = tree.fold(&state, Some("src"));
    assert_eq!(
        tree.labels(&state, ""),
        ["src", "inner", "a.txt", "lib.rs", "src2", "z.md"]
    );
    state = tree.fold(&state, Some("src/inner"));
    state = tree.fold(&state, Some("src2"));
    assert_eq!(
        tree.labels(&state, ""),
        [
            "src", "inner", "run.rs", "a.txt", "lib.rs", "src2", "main.ts", "z.md"
        ]
    );
    state = tree.fold(&state, Some("src"));
    assert_eq!(tree.labels(&state, ""), ["src", "src2", "main.ts", "z.md"]);
    assert_eq!(tree.excluded(&state), [] as [&str; 0]);
    assert_eq!(
        tree.labels(&state, "*.rs|*.md"),
        ["src", "inner", "run.rs", "lib.rs", "z.md"]
    );
    assert_eq!(
        tree.labels(&state, "src/"),
        ["src", "inner", "run.rs", "a.txt", "lib.rs"]
    );
    assert_eq!(tree.labels(&state, ""), ["src", "src2", "main.ts", "z.md"]);
}

#[test]
fn showing_a_mixed_folder_preserves_hidden_siblings() {
    let tree = Arc::new(project());
    let mut files = FileTree::default();
    let hidden = ["src/lib.rs", "z.md"].map(|path| RelativePath::new(path).expect("путь"));
    let state = FileTreeState::new(
        hidden.into(),
        std::collections::BTreeSet::default(),
        (false, false),
    );
    files.load(Arc::clone(&tree), state);
    assert_eq!(files.check_state(None), CheckboxState::Indeterminate);
    assert_eq!(files.check_state(Some("src")), CheckboxState::Indeterminate);
    assert_eq!(tree.excluded(&files.toggle(Some("src"))), ["z.md"]);
}

#[test]
fn hidden_children_make_the_whole_branch_unchecked() {
    let tree = Arc::new(project());
    let mut files = FileTree::default();
    let hidden = ["src/inner/run.rs", "src/lib.rs", "src/a.txt"]
        .map(|path| RelativePath::new(path).expect("путь"));
    files.load(
        Arc::clone(&tree),
        FileTreeState::new(
            hidden.into(),
            std::collections::BTreeSet::default(),
            (false, false),
        ),
    );
    assert!(files.is_path_hidden("src"));
    assert!(files.is_path_hidden("src/inner"));
    assert_eq!(tree.excluded(&files.toggle(Some("src"))), [] as [&str; 0]);
}

#[test]
fn hiding_a_branch_excludes_its_descendants_but_not_its_namesake() {
    let tree = Arc::new(project());
    let mut files = FileTree::default();
    files.load(Arc::clone(&tree), FileTreeState::default());
    let state = files.toggle(Some("src"));
    assert_eq!(
        tree.excluded(&state),
        ["src/a.txt", "src/inner/run.rs", "src/lib.rs"]
    );
    files.load(Arc::clone(&tree), state);
    let state = files.toggle(Some("src/inner/run.rs"));
    assert_eq!(tree.excluded(&state), ["src/a.txt", "src/lib.rs"]);
    files.load(Arc::clone(&tree), state);
    let state = files.toggle(None);
    assert_eq!(tree.excluded(&state), [] as [&str; 0]);
    files.load(Arc::clone(&tree), state);
    let state = files.toggle(None);
    assert_eq!(tree.excluded(&state).len(), 5);
    files.load(Arc::clone(&tree), state);
    let state = files.toggle(None);
    assert_eq!(tree.excluded(&state), [] as [&str; 0]);
}

#[test]
fn new_files_inherit_the_nearest_rule_after_reopening_a_folder() {
    // В скрытом корне показываем src, но скрываем один файл.
    let tree = Arc::new(project());
    let mut files = FileTree::default();
    files.load(Arc::clone(&tree), FileTreeState::default());
    for path in [None, Some("src")] {
        files.load(Arc::clone(&tree), files.toggle(path));
    }

    // Сворачиваем родителя и восстанавливаем дерево из сохранённых данных.
    let expanded = tree.fold(&files.toggle(Some("src/lib.rs")), Some("src/inner"));
    let collapsed = tree.fold(&expanded, Some("src"));
    let saved = serde_json::to_string(&collapsed).expect("состояние дерева");
    let restored = serde_json::from_str(&saved).expect("сохранённое дерево");
    let reopened = tree.fold(&restored, Some("src"));
    let visibility = files.load(Arc::clone(&tree), reopened.clone());

    // Раскрытие потомка и правила видимости не зависят друг от друга.
    assert!(tree.labels(&reopened, "").contains(&"run.rs"));
    assert!(visibility.hides("new.rs"));
    assert!(visibility.hides("src2/new.rs"));
    assert!(!visibility.hides("src/new.rs"));
    assert!(visibility.hides("src/lib.rs"));
    assert_eq!(files.check_state(None), CheckboxState::Indeterminate);
    assert_eq!(files.check_state(Some("src")), CheckboxState::Indeterminate);
}

#[test]
fn parent_toggle_clears_absent_exceptions_only_in_its_branch() {
    // Временно нет двух явно показанных файлов в разных скрытых ветках.
    let mut files = FileTree::default();
    let original = Arc::new(project());
    files.load(Arc::clone(&original), FileTreeState::default());
    for path in [None, Some("src/lib.rs")] {
        files.load(Arc::clone(&original), files.toggle(path));
    }
    let partial = Arc::new(Tree::new([RelativePath::new("src/a.txt").expect("путь")]));
    let state = files.toggle(Some("src2/main.ts"));
    files.load(Arc::clone(&partial), state);

    // Показываем и снова скрываем src, пока исключения нет в дереве.
    let shown = files.toggle(Some("src"));
    files.load(partial, shown);
    let visibility = files.load(original, files.toggle(Some("src")));

    // Возвращённый файл наследует правило папки, соседнее исключение остаётся.
    assert!(visibility.hides("src/lib.rs"));
    assert!(!visibility.hides("src2/main.ts"));
    assert!(visibility.hides("src2/new.ts"));
}
