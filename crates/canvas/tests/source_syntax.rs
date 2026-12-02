//! Регрессии нативных лексических классов на границе `SourceExcerpt`.

use codeview_canvas::{SourceExcerpt, SourceLine, SyntaxRole};

fn spans(line: &SourceLine) -> Vec<(&str, u8)> {
    line.spans()
        .iter()
        .map(|span| (span.text(), span.class_index()))
        .collect()
}

#[test]
fn block_comment_role_continues_across_lines() {
    let source = SourceExcerpt::new("/* первый\nвторой */");

    assert!(source.lines().iter().all(|line| {
        line.spans()
            .iter()
            .all(|span| span.role() == SyntaxRole::Comment)
    }));
}

#[test]
fn block_comment_stops_at_first_closing_delimiter() {
    let source = SourceExcerpt::new("/* a /* b */ c */");

    assert_eq!(
        spans(source.lines().first().expect("строка исходника")),
        [("/* a /* b */", 3), (" c */", 0)]
    );
}

#[test]
fn confirmed_native_classes_reach_source_spans() {
    let source = SourceExcerpt::new("fn main() { println!(\"//\"); }\nlet value = 123abc;");

    assert_eq!(
        spans(source.lines().first().expect("первая строка")),
        [
            ("fn", 1),
            (" ", 0),
            ("main", 6),
            ("() { ", 0),
            ("println", 8),
            ("!(", 0),
            ("\"//\"", 2),
            ("); }", 0),
        ]
    );
    assert_eq!(
        spans(source.lines().get(1).expect("вторая строка")),
        [("let", 1), (" value = ", 0), ("123abc", 4), (";", 0)]
    );
}

#[test]
fn declaration_words_and_line_directives_use_distinct_classes() {
    let source = SourceExcerpt::new("struct Item {}\n#![warn(dead_code)]");

    assert_eq!(source.lines()[0].spans()[0].class_index(), 5);
    assert_eq!(spans(&source.lines()[1]), [("#![warn(dead_code)]", 8)]);
}

#[test]
fn python_profile_is_ascii_case_insensitive_and_preserves_multiline_strings() {
    let source = SourceExcerpt::for_path("# привет\n\"\"\"мир🦀\nещё\"\"\"", "src/ПРИМЕР.PY");

    assert_eq!(spans(&source.lines()[0]), [("# привет", 3)]);
    assert_eq!(spans(&source.lines()[1]), [("\"\"\"мир🦀", 2)]);
    assert_eq!(spans(&source.lines()[2]), [("ещё\"\"\"", 2)]);
}

#[test]
fn filename_without_extension_does_not_select_python_profile() {
    let source = SourceExcerpt::for_path("# note", "py");

    assert_eq!(spans(&source.lines()[0]), [("# note", 8)]);
}

#[test]
fn unicode_identifiers_and_text_survive_lexing_without_byte_boundary_changes() {
    let text = "let привет = \"мир🦀\"; // комментарий\nфункция (\"да\")";
    let source = SourceExcerpt::new(text);

    for (expected, line) in text.lines().zip(source.lines()) {
        assert_eq!(
            line.spans()
                .iter()
                .map(|span| span.text())
                .collect::<String>(),
            expected
        );
    }
    assert_eq!(
        spans(&source.lines()[1]),
        [("функция", 6), (" (", 0), ("\"да\"", 2), (")", 0)]
    );
}
