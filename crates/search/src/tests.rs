use std::{collections::BTreeSet, fs};

use codeview_model::{ByteOffset, FileId, Location, RelativePath, RootId, TextRange};
use codeview_source::{SourceSnapshot, SourceTracker};
use tempfile::TempDir;

use crate::{FolderId, PathId, SearchError, SearchIndex, SearchOutcome};

mod compiled;
mod roots;

struct Fixture {
    _temp: TempDir,
    root: RootId,
    tracker: SourceTracker,
}

impl Fixture {
    fn new(files: &[(&str, &str)]) -> Self {
        let temp = TempDir::new().expect("временный каталог должен создаваться");
        for (path, content) in files {
            write(temp.path(), path, content);
        }
        let root = RootId::new();
        let tracker = SourceTracker::new(root, temp.path()).expect("tracker должен запускаться");
        let generation = tracker.start_scan().expect("поколение должно создаваться");
        drop(tracker.scan(&generation).expect("scan должен завершаться"));
        Self {
            _temp: temp,
            root,
            tracker,
        }
    }

    fn file(&self, path: &str) -> FileId {
        FileId::new(self.root, relative(path))
    }

    fn folder(&self, path: &str) -> PathId {
        PathId::Folder(FolderId::new(self.root, relative(path)))
    }

    fn snapshot(&self) -> SourceSnapshot {
        self.tracker.snapshot()
    }

    fn displayed(&self) -> BTreeSet<FileId> {
        self.snapshot()
            .files()
            .map(|file| file.metadata().id().clone())
            .collect()
    }

    fn reconcile(&self, paths: &[&str]) -> Vec<codeview_source::SourceChange> {
        let paths: Vec<_> = paths.iter().map(|path| relative(path)).collect();
        self.tracker
            .reconcile_paths(&paths)
            .expect("изменения должны применяться")
    }
}

fn relative(path: &str) -> RelativePath {
    RelativePath::new(path).expect("тестовый путь должен быть валидным")
}

fn write(root: &std::path::Path, path: &str, content: &str) {
    let absolute = root.join(path);
    fs::create_dir_all(absolute.parent().expect("у файла есть родитель"))
        .expect("родительские каталоги должны создаваться");
    fs::write(absolute, content).expect("тестовый файл должен записываться");
}

#[test]
fn indexed_document_shares_source_bytes() {
    // Arrange: снимок содержит непустой текст UTF-8.
    let fixture = Fixture::new(&[("src/a.rs", "Привет\n")]);
    let snapshot = fixture.snapshot();
    let id = fixture.file("src/a.rs");
    let source = snapshot.get_file(&id).expect("файл есть в снимке");

    // Act: получаем документ из построенного индекса.
    let document = SearchIndex::from_snapshot(&snapshot)
        .document(&id)
        .expect("текст есть в индексе");

    // Assert: индекс не хранит вторую копию содержимого.
    assert_eq!(document.as_ptr(), source.content().as_ptr());
}

#[test]
fn non_utf8_blob_keeps_its_bytes_but_has_no_search_document() {
    // Arrange: ресурс содержит нулевой байт и недопустимый UTF-8.
    let root = RootId::new();
    let id = FileId::new(root, relative("image.png"));
    let bytes = b"\0\xff";
    let blobs = [(id.path().clone(), bytes.to_vec())].into();
    let (snapshot, _) = SourceSnapshot::from_blobs(root, blobs);

    // Act: строим индекс для снимка из Git.
    let index = SearchIndex::from_snapshot(&snapshot);

    // Assert: ресурс доступен как файл, но не как текст.
    let source = snapshot.get_file(&id).expect("ресурс есть в снимке");
    assert_eq!(source.content(), bytes);
    assert_eq!(index.document(&id), None);
    assert_eq!(index.find_in_file("a", &id), Err(SearchError::NonUtf8(id)));
}

#[test]
fn path_search_ranks_exact_names_case_insensitively() {
    let fixture = Fixture::new(&[
        ("tests/main.rs", "test"),
        ("src/Main.rs", "code"),
        ("README.md", "main"),
    ]);
    let index = SearchIndex::from_snapshot(&fixture.snapshot());

    let result = index.find_paths("MAIN");

    assert_eq!(
        result,
        SearchOutcome::Matches(vec![
            PathId::File(fixture.file("src/Main.rs")),
            PathId::File(fixture.file("tests/main.rs")),
        ])
    );
}

#[test]
fn path_search_matches_partial_paths_and_parent_folders() {
    let fixture = Fixture::new(&[
        ("src/Main.rs", "code"),
        ("src/nested/mod.rs", "module"),
        ("tests/main.rs", "test"),
    ]);
    let index = SearchIndex::from_snapshot(&fixture.snapshot());

    let partial = index.find_paths("SRC/MA");
    let folder = index.find_paths("NESTED");

    assert_eq!(
        partial,
        SearchOutcome::Matches(vec![PathId::File(fixture.file("src/Main.rs"))])
    );
    assert_eq!(
        folder,
        SearchOutcome::Matches(vec![
            fixture.folder("src/nested"),
            PathId::File(fixture.file("src/nested/mod.rs")),
        ])
    );
}

#[test]
fn path_ids_expose_stable_domain_root_and_path() {
    let root = RootId::new();
    let file_path = relative("src/Main.rs");
    let folder_path = relative("src");
    let ids = [
        (
            PathId::File(FileId::new(root, file_path.clone())),
            file_path,
        ),
        (
            PathId::Folder(FolderId::new(root, folder_path.clone())),
            folder_path,
        ),
    ];

    for (id, path) in ids {
        assert_eq!(id.root(), root);
        assert_eq!(id.path(), &path);
    }
}

#[test]
fn code_search_returns_exact_matches_with_line_and_byte_ranges() {
    let fixture = Fixture::new(&[
        (
            "src/a.rs",
            "let token = 1;\nprintln!(\"token\");\nlet TOKEN = 3;\n",
        ),
        ("src/b.rs", "token\n"),
        ("src/hidden.rs", "token\n"),
    ]);
    let index = SearchIndex::from_snapshot(&fixture.snapshot());
    let displayed = BTreeSet::from([fixture.file("src/a.rs"), fixture.file("src/b.rs")]);

    let result = index.find_in_code("token", &displayed);

    let SearchOutcome::Matches(matches) = result else {
        panic!("ожидались три совпадения");
    };
    let actual: Vec<_> = matches
        .iter()
        .map(|item| {
            (
                item.location().file().clone(),
                item.line().get(),
                item.location().range().start().get(),
                item.location().range().end().get(),
            )
        })
        .collect();
    assert_eq!(
        actual,
        vec![
            (fixture.file("src/a.rs"), 1, 4, 9),
            (fixture.file("src/a.rs"), 2, 25, 30),
            (fixture.file("src/b.rs"), 1, 0, 5),
        ]
    );
}

#[test]
fn file_search_limits_matches_to_the_selected_file() {
    let fixture = Fixture::new(&[("src/a.rs", "alpha\nalpha\n"), ("src/b.rs", "alpha\n")]);
    let index = SearchIndex::from_snapshot(&fixture.snapshot());

    let result = index
        .find_in_file("alpha", &fixture.file("src/b.rs"))
        .expect("выбранный файл проиндексирован");

    let SearchOutcome::Matches(matches) = result else {
        panic!("ожидалось одно совпадение");
    };
    assert_eq!(matches.len(), 1);
    let first = matches
        .first()
        .expect("одно совпадение должно существовать");
    assert_eq!(first.location().file(), &fixture.file("src/b.rs"));
    assert_eq!(first.line().get(), 1);
}

#[test]
fn line_number_uses_utf8_byte_offsets_and_crlf_lines() {
    let fixture = Fixture::new(&[("src/a.rs", "α\r\nβ\n")]);
    let index = SearchIndex::from_snapshot(&fixture.snapshot());
    let location = Location::new(
        fixture.file("src/a.rs"),
        TextRange::new(ByteOffset::new(4), ByteOffset::new(6))
            .expect("диапазон должен быть валидным"),
    );

    assert_eq!(
        index.line_number(&location).map(crate::LineNumber::get),
        Some(2)
    );
    let split_character = Location::new(
        fixture.file("src/a.rs"),
        TextRange::new(ByteOffset::new(4), ByteOffset::new(5)).expect("диапазон байтов"),
    );
    assert_eq!(index.line_number(&split_character), None);
}

#[test]
fn line_number_returns_none_for_missing_files_and_out_of_bounds_ranges() {
    let fixture = Fixture::new(&[("src/a.rs", "alpha\n")]);
    let index = SearchIndex::from_snapshot(&fixture.snapshot());
    let missing = Location::new(
        fixture.file("src/missing.rs"),
        TextRange::new(ByteOffset::new(0), ByteOffset::new(1))
            .expect("диапазон должен быть валидным"),
    );
    let out_of_bounds = Location::new(
        fixture.file("src/a.rs"),
        TextRange::new(ByteOffset::new(5), ByteOffset::new(7))
            .expect("диапазон должен быть валидным"),
    );

    assert_eq!(index.line_number(&missing), None);
    assert_eq!(index.line_number(&out_of_bounds), None);
}

#[test]
fn line_number_uses_updated_text_after_file_edit() {
    let fixture = Fixture::new(&[("src/a.rs", "first\nsecond\n")]);
    let mut index = SearchIndex::from_snapshot(&fixture.snapshot());
    write(
        fixture.tracker.root_path(),
        "src/a.rs",
        "first\ninserted\nsecond\n",
    );
    let changes = fixture.reconcile(&["src/a.rs"]);
    index
        .apply_changes(&fixture.snapshot(), &changes)
        .expect("изменение должно применяться");
    let location = Location::new(
        fixture.file("src/a.rs"),
        TextRange::new(ByteOffset::new(15), ByteOffset::new(21))
            .expect("диапазон должен быть валидным"),
    );

    assert_eq!(
        index.line_number(&location).map(crate::LineNumber::get),
        Some(3)
    );
}

#[test]
fn all_modes_distinguish_empty_queries_and_no_matches() {
    let fixture = Fixture::new(&[("src/a.rs", "alpha\n")]);
    let index = SearchIndex::from_snapshot(&fixture.snapshot());
    let file = fixture.file("src/a.rs");

    let empty_paths = index.find_paths("");
    let empty_code = index.find_in_code("", &fixture.displayed());
    let empty_file = index.find_in_file("", &file);
    let absent_paths = index.find_paths("absent");
    let absent_code = index.find_in_code("absent", &fixture.displayed());
    let absent_file = index.find_in_file("absent", &file);

    assert_eq!(empty_paths, SearchOutcome::EmptyQuery);
    assert_eq!(empty_code, SearchOutcome::EmptyQuery);
    assert_eq!(empty_file, Ok(SearchOutcome::EmptyQuery));
    assert_eq!(absent_paths, SearchOutcome::NoMatches);
    assert_eq!(absent_code, SearchOutcome::NoMatches);
    assert_eq!(absent_file, Ok(SearchOutcome::NoMatches));
}

#[test]
fn incremental_updates_match_a_clean_rebuild() {
    let fixture = Fixture::new(&[("src/old.rs", "alpha\nbeta\n"), ("src/keep.rs", "alpha\n")]);
    let mut index = SearchIndex::from_snapshot(&fixture.snapshot());
    let stable = PathId::File(fixture.file("src/old.rs"));

    write(fixture.tracker.root_path(), "src/old.rs", "gamma\n");
    write(fixture.tracker.root_path(), "src/new.rs", "alpha\nalpha\n");
    fs::remove_file(fixture.tracker.root_path().join("src/keep.rs"))
        .expect("файл должен удаляться");
    let changes = fixture.reconcile(&["src/old.rs", "src/new.rs", "src/keep.rs"]);
    index
        .apply_changes(&fixture.snapshot(), &changes)
        .expect("incremental update должен применяться");

    let rebuilt = SearchIndex::from_snapshot(&fixture.snapshot());
    assert_eq!(index.find_paths("src"), rebuilt.find_paths("src"));
    assert_eq!(
        index.find_in_code("alpha", &fixture.displayed()),
        rebuilt.find_in_code("alpha", &fixture.displayed())
    );
    assert_eq!(
        index.find_paths("old"),
        SearchOutcome::Matches(vec![stable])
    );
}

#[test]
fn removed_file_disappears_from_results_and_selected_search() {
    let fixture = Fixture::new(&[("src/obsolete.rs", "alpha\n")]);
    let mut index = SearchIndex::from_snapshot(&fixture.snapshot());
    let removed = fixture.file("src/obsolete.rs");

    fs::remove_file(fixture.tracker.root_path().join("src/obsolete.rs"))
        .expect("файл должен удаляться");
    let changes = fixture.reconcile(&["src/obsolete.rs"]);
    index
        .apply_changes(&fixture.snapshot(), &changes)
        .expect("удаление должно применяться");

    assert_eq!(index.find_paths("obsolete"), SearchOutcome::NoMatches);
    assert_eq!(
        index.find_in_file("alpha", &removed),
        Err(SearchError::UnknownFile(removed.clone()))
    );
    assert_eq!(
        index.find_in_code("alpha", &BTreeSet::from([removed])),
        SearchOutcome::NoMatches
    );
}
