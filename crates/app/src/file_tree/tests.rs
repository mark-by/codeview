use super::{FileTree, Node, Tree};
use codeview_model::RelativePath;
use codeview_persistence::FileTreeState;
use std::sync::Arc;

#[test]
fn hiding_an_indexed_file_reuses_its_relative_path() {
    let path = RelativePath::new("src/lib.rs").expect("путь файла");
    let tree = Arc::new(Tree::new([path.clone()]));
    let mut files = FileTree::default();
    files.load(tree, FileTreeState::default());

    let state = files.toggle(Some(path.as_str()));

    let hidden = state.hidden().get(&path).expect("правило скрытия файла");
    assert!(std::ptr::eq(hidden.as_str(), path.as_str()));
}

#[test]
fn folders_precede_files_with_overlapping_names() {
    let paths = ["a", "a.txt", "a/lib.rs", "a-folder/main.rs", "a/lib.rs"]
        .map(|path| RelativePath::new(path).expect("путь файла"));
    let tree = Tree::new(paths);

    let labels = tree.labels(&FileTreeState::default(), "*");

    assert_eq!(labels, ["a", "lib.rs", "a-folder", "main.rs", "a", "a.txt"]);
}

#[test]
fn node_storage_fits_in_six_machine_words() {
    assert!(std::mem::size_of::<Node>() <= 6 * std::mem::size_of::<usize>());
}

#[test]
fn path_lookup_keeps_root_and_nested_namesakes_separate() {
    let paths = [
        "pkg/z.rs",
        "pkg",
        "pkg/nested/a.rs",
        "pkg/a.rs",
        "pkg/nested/z.rs",
        "a.rs",
        "pkg/nested",
        "pkg/a.rs",
    ]
    .map(|path| RelativePath::new(path).expect("путь файла"));
    let tree = Tree::new(paths);

    let found = [
        "pkg",
        "a.rs",
        "pkg/nested",
        "pkg/nested/a.rs",
        "nested/a.rs",
    ]
    .map(|path| tree.node(path).map(|node| (node.path.as_str(), node.files)));

    assert_eq!(
        found,
        [
            Some(("pkg", 1)),
            Some(("a.rs", 1)),
            Some(("pkg/nested", 1)),
            Some(("pkg/nested/a.rs", 1)),
            None,
        ]
    );
    assert_eq!(tree.file_count(), 7);
}
