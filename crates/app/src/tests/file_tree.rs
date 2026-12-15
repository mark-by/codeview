use crate::file_tree::Tree;
use codeview_model::RelativePath;
use codeview_persistence::FileTreeState;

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
    assert_eq!(
        tree.labels(&state, ""),
        [
            "src", "inner", "run.rs", "a.txt", "lib.rs", "src2", "main.ts", "z.md"
        ]
    );
    state = Tree::fold(&state, Some("src"));
    assert_eq!(tree.labels(&state, ""), ["src", "src2", "main.ts", "z.md"]);
    assert!(tree.excluded(&state).is_empty());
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
fn hiding_a_branch_excludes_its_descendants_but_not_its_namesake() {
    let tree = project();
    let state = tree.toggle(&FileTreeState::default(), Some("src"));
    assert_eq!(
        tree.excluded(&state),
        ["src/a.txt", "src/inner/run.rs", "src/lib.rs"]
    );
    let state = tree.toggle(&state, Some("src/inner/run.rs"));
    assert_eq!(tree.excluded(&state), ["src/a.txt", "src/lib.rs"]);
    let state = tree.toggle(&state, None);
    assert_eq!(tree.excluded(&state).len(), 5);
    let state = tree.toggle(&state, None);
    assert!(tree.excluded(&state).is_empty());
}
