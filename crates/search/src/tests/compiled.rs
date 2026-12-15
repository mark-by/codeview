use std::sync::Arc;

use super::{Fixture, PathId, SearchIndex, write};
use crate::{CodeQuery, QueryError};

#[test]
fn malformed_inputs_identify_the_invalid_field() {
    assert!(matches!(
        CodeQuery::compile("", (true, false), ""),
        Err(QueryError::Empty)
    ));
    assert!(matches!(
        CodeQuery::compile("(", (true, true), ""),
        Err(QueryError::Pattern(_))
    ));
    assert!(matches!(
        CodeQuery::compile("(", (true, false), "["),
        Err(QueryError::Mask(_))
    ));
}

#[test]
fn literal_groups_preserve_utf8_offsets_and_original_lines() {
    let fixture = Fixture::new(&[
        ("z.rs", "Ё. Ё!"),
        ("src/a.rs", "🙂ё.\r\n中Ё.\n"),
        ("src/b.md", "ё."),
    ]);
    let index = Arc::new(SearchIndex::from_snapshot(&fixture.snapshot()));
    let worker = Arc::clone(&index);
    let query = CodeQuery::compile("ё.", (false, false), "*.rs").expect("литерал");

    let results = std::thread::spawn(move || worker.search_code(&query, |_| true))
        .join()
        .expect("поток завершился")
        .expect("поиск завершился");

    let groups: Vec<_> = results
        .groups()
        .iter()
        .map(|g| (g.file().clone(), g.range()))
        .collect();
    assert_eq!(
        groups,
        [
            (fixture.file("src/a.rs"), 0..2),
            (fixture.file("z.rs"), 2..3)
        ]
    );
    let hits: Vec<_> = results
        .hits()
        .iter()
        .map(|hit| {
            let range = hit.location().range();
            (
                hit.line().get(),
                range.start().get(),
                range.end().get(),
                index.snippet(hit),
            )
        })
        .collect();
    assert_eq!(
        hits,
        [
            (1, 4, 7, Some("🙂ё.")),
            (2, 12, 15, Some("中Ё.")),
            (1, 0, 3, Some("Ё. Ё!"))
        ]
    );
}

#[test]
fn regex_skips_zero_width_and_honors_case_and_directory_mask() {
    let fixture = Fixture::new(&[
        ("src/a.rs", "a1 A2"),
        ("src/sub/a.rs", "A3"),
        ("test/a.rs", "A4"),
    ]);
    let index = SearchIndex::from_snapshot(&fixture.snapshot());
    let query = CodeQuery::compile(r"^|A\d|$", (true, true), "src/*.rs").expect("выражение");
    let mut last = None;

    let results = index
        .search_code(&query, |p| {
            last = Some((p.scanned(), p.total(), p.matches()));
            true
        })
        .expect("поиск завершился");

    assert_eq!(last, Some((3, 3, 1)));
    let [hit] = results.hits() else {
        panic!("ожидалось только A2")
    };
    assert_eq!(hit.location().file(), &fixture.file("src/a.rs"));
    assert_eq!(hit.location().range().start().get(), 3);
}

#[test]
fn zero_width_patterns_return_no_hits_or_groups_on_large_input() {
    let fixture = Fixture::new(&[("a.rs", &"🙂x\n".repeat(131_072))]);
    let index = SearchIndex::from_snapshot(&fixture.snapshot());

    for pattern in [".*?", "^"] {
        let query = CodeQuery::compile(pattern, (true, true), "").expect("выражение");
        let results = index
            .search_code(&query, |_| true)
            .expect("поиск завершился");

        assert_eq!(results.hits(), []);
        assert_eq!(results.groups().len(), 0);
    }
}

#[test]
fn large_file_reports_bounded_progress_even_for_zero_width_matches() {
    const CHARACTERS: usize = 16_384;
    const MIN_BATCH: usize = 32;
    const MAX_BATCH: usize = 1024;
    let fixture = Fixture::new(&[("a.rs", &"x".repeat(CHARACTERS))]);
    let index = SearchIndex::from_snapshot(&fixture.snapshot());

    for (pattern, expected_hits) in [("x", CHARACTERS), (".*?", 0)] {
        let query = CodeQuery::compile(pattern, (true, true), "").expect("выражение");
        let mut checkpoints = Vec::new();

        let results = index
            .search_code(&query, |progress| {
                if progress.scanned() == 0 {
                    checkpoints.push(progress.matches());
                }
                true
            })
            .expect("поиск завершился");

        assert_eq!(results.hits().len(), expected_hits);
        assert_eq!(checkpoints.first(), Some(&0));
        // Пустые диапазоны не меняют счётчик, но поиск должен регулярно проверять отмену.
        let updates = checkpoints.len().saturating_sub(1);
        assert!(
            ((CHARACTERS / MAX_BATCH).saturating_sub(1)..=CHARACTERS / MIN_BATCH)
                .contains(&updates),
            "{pattern}: {updates} промежуточных обновлений"
        );
        if expected_hits == 0 {
            assert!(checkpoints.iter().all(|&hits| hits == 0));
            continue;
        }
        for (&previous, &current) in checkpoints.iter().zip(checkpoints.iter().skip(1)) {
            let batch = current.saturating_sub(previous);
            assert!(
                (MIN_BATCH..=MAX_BATCH).contains(&batch),
                "{previous} → {current}"
            );
        }
        let last = checkpoints.last().expect("поиск сообщил о старте");
        assert!(expected_hits.saturating_sub(*last) <= MAX_BATCH);
    }
}

#[test]
fn cancellation_discards_partial_results_inside_one_file() {
    let fixture = Fixture::new(&[("a.rs", &"x".repeat(8192))]);
    let index = SearchIndex::from_snapshot(&fixture.snapshot());
    let query = CodeQuery::compile("x", (true, false), "").expect("литерал");

    let result = index.search_code(&query, |p| !(1..8192).contains(&p.matches()));

    assert!(result.is_none());
}

#[test]
fn edited_file_invalidates_old_snippet_and_removes_last_group() {
    let fixture = Fixture::new(&[("a.rs", "old")]);
    let mut index = SearchIndex::from_snapshot(&fixture.snapshot());
    let query = CodeQuery::compile("old", (true, false), "").expect("литерал");
    let before = index
        .search_code(&query, |_| true)
        .expect("поиск завершился");
    write(fixture.tracker.root_path(), "a.rs", "new");
    let changes = fixture.reconcile(&["a.rs"]);

    index
        .apply_changes(&fixture.snapshot(), &changes)
        .expect("обновление");

    assert_eq!(
        index.snippet(before.hits().first().expect("старый текст")),
        None
    );
    let after = index
        .search_code(&query, |_| true)
        .expect("поиск завершился");
    assert_eq!(after.hits(), []);
    assert!(after.groups().is_empty());
}

#[test]
fn paths_merge_inventory_and_index_without_duplicate_files_or_folders() {
    let fixture = Fixture::new(&[("src/A.rs", "code")]);
    let code = fixture.file("src/A.rs");
    let image = fixture.file("src/P.png");
    let inventory = [(image.clone(), 42), (code.clone(), 4)].into();
    let index = SearchIndex::from_snapshot(&fixture.snapshot()).with_inventory(&inventory);

    let mut paths: Vec<_> = index.paths().collect();

    paths.sort_by_key(|(_, path)| *path);
    assert_eq!(
        paths,
        [
            (fixture.folder("src"), "src"),
            (PathId::File(code), "src/a.rs"),
            (PathId::File(image), "src/p.png")
        ]
    );
}
