use std::{collections::BTreeSet, ptr};

use codeview_model::{RelativePath, RootId};

use super::*;
use crate::{CanvasContent, DiffHunk, Viewport};

fn file(root: RootId, path: &str) -> FileId {
    FileId::new(root, RelativePath::new(path).expect("относительный путь"))
}

fn content(sources: Sources) -> CanvasContent {
    CanvasContent::new(Arc::default(), sources, BTreeSet::new())
}

fn prepare(content: CanvasContent, options: &DiffOptions) -> CanvasScene {
    CanvasScene::from_content(
        content.with_comparison(Some(options.clone())),
        Viewport::new(1200., 800.),
    )
    .expect("сцена сравнения")
}

fn layer<'a>(scene: &'a CanvasScene, file: &FileId) -> &'a Arc<DiffRows> {
    scene.diff_layer(file).expect("строки сравнения")
}

fn base(rows: &DiffRows) -> &SourceExcerpt {
    rows.base().expect("базовый исходник")
}

#[test]
fn gap_reuses_rows_of_other_files_and_base_of_opened_file() {
    let root = RootId::new();
    let target = file(root, "file_0.rs");
    let working = format!("{}new\n{}", "same\n".repeat(16), "same\n".repeat(16));
    let baseline: Arc<str> = working.replace("new", "old").into();
    let sources: Sources = (0..64)
        .map(|index| {
            let file = file(root, &format!("file_{index}.rs"));
            let source = SourceExcerpt::for_path(&working, file.path().as_str()).with_diff(
                Some(Arc::clone(&baseline)),
                vec![DiffHunk::from_ranges(16..17, 16..17)],
            );
            (file, Arc::new(source))
        })
        .collect();

    let counts = [DiffMode::Split, DiffMode::Unified].map(|mode| {
        let mut options = DiffOptions {
            mode,
            collapse: true,
            ..DiffOptions::default()
        };
        let before = prepare(content(sources.clone()), &options);
        assert_eq!(layer(&before, &target).expanded_gap(1), Some(0));
        options.expanded.insert((target.clone(), 0));
        let after = prepare(before.content(), &options);

        assert_eq!(layer(&after, &target).expanded_gap(1), None);
        assert_eq!(layer(&after, &target).expanded_gap(32), Some(19));
        assert_eq!(
            layer(&after, &target).as_ref(),
            &sources
                .get(&target)
                .expect("рабочий исходник")
                .project_diff(&target, &options)
                .expect("холодная проекция"),
        );
        let (reused_files, reused_rows, new_bases) = sources.keys().fold(
            (0, 0, 0),
            |(files, rows, bases), file| {
                let old = layer(&before, file);
                let new = layer(&after, file);
                let reused = Arc::ptr_eq(old, new);
                (
                    files + usize::from(reused),
                    rows + if reused { new.rows().len() } else { 0 },
                    bases + usize::from(!ptr::eq(base(old), base(new))),
                )
            },
        );
        eprintln!("{mode:?}: reused_files={reused_files}/64 reused_rows={reused_rows} new_base_excerpts={new_bases}");
        (reused_files, reused_rows, new_bases)
    });

    assert_eq!(counts, [(63, 504, 0); 2]);
}

#[test]
fn working_edit_reprojects_rows_but_reuses_unchanged_base() {
    let file = file(RootId::new(), "working.rs");
    let baseline: Arc<str> = Arc::from("old\n");
    let working = |text| {
        Arc::new(SourceExcerpt::new(text).with_diff(
            Some(Arc::clone(&baseline)),
            vec![DiffHunk::from_ranges(0..1, 0..1)],
        ))
    };
    let options = DiffOptions {
        mode: DiffMode::Unified,
        ..DiffOptions::default()
    };
    let before = prepare(
        content([(file.clone(), working("first\n"))].into()),
        &options,
    );
    let source = working("second\n");
    let mut next = before.content();
    next.sources = Arc::new([(file.clone(), Arc::clone(&source))].into());
    let after = prepare(next, &options);
    let actual = layer(&after, &file);

    assert_eq!(
        actual.as_ref(),
        &source
            .project_diff(&file, &options)
            .expect("холодная проекция"),
    );
    assert!(ptr::eq(base(layer(&before, &file)), base(actual)));
}

#[test]
fn replacing_removed_source_invalidates_rows_and_base() {
    let file = file(RootId::new(), "deleted.rs");
    let deleted = |text| {
        Arc::new(SourceExcerpt::new("").with_diff(
            Some(Arc::from(text)),
            vec![DiffHunk::from_ranges(0..1, 0..0)],
        ))
    };
    let options = DiffOptions {
        mode: DiffMode::Split,
        ..DiffOptions::default()
    };
    let before = prepare(
        content(Sources::new()).with_removed([(file.clone(), deleted("old"))].into()),
        &options,
    );
    let source = deleted("replacement");
    let next = before
        .content()
        .with_removed([(file.clone(), Arc::clone(&source))].into());
    let after = prepare(next, &options);
    let actual = layer(&after, &file);

    assert_eq!(
        actual.as_ref(),
        &source
            .project_diff(&file, &options)
            .expect("холодная проекция"),
    );
    assert!(!ptr::eq(base(layer(&before, &file)), base(actual)));
}

#[test]
fn changed_row_options_match_a_cold_projection() {
    let file = file(RootId::new(), "options.rs");
    let source = Arc::new(SourceExcerpt::new("0\n1\n2\nnew\n4\n5\n6\n").with_diff(
        Some(Arc::from("0\n1\n2\nold\n4\n5\n6\n")),
        vec![DiffHunk::from_ranges(3..4, 3..4)],
    ));
    let options = DiffOptions {
        mode: DiffMode::Split,
        collapse: true,
        context: 1,
        expanded: [(file.clone(), 0)].into(),
        ..DiffOptions::default()
    };
    let before = prepare(
        content([(file.clone(), Arc::clone(&source))].into()),
        &options,
    );

    for next in [
        DiffOptions {
            mode: DiffMode::Unified,
            ..options.clone()
        },
        DiffOptions {
            collapse: false,
            ..options.clone()
        },
        DiffOptions {
            context: 0,
            ..options.clone()
        },
        DiffOptions {
            expanded: BTreeSet::new(),
            ..options
        },
    ] {
        let after = prepare(before.content(), &next);
        let expected = source
            .project_diff(&file, &next)
            .expect("холодная проекция");
        assert_ne!(layer(&before, &file).as_ref(), &expected);
        assert_eq!(layer(&after, &file).as_ref(), &expected);
    }
}
