use codeview_canvas::SourceExcerpt;
use codeview_model::{FileId, RelativePath, RootId};

use crate::app::{
    symbol_targets::{SymbolTarget, line_start_offsets, line_tokens},
    symbols::SymbolClass,
};

#[test]
fn code_card_targets_preserve_utf8_and_crlf_byte_offsets() {
    let file = FileId::new(
        RootId::new(),
        RelativePath::new("src/main.rs").expect("fixture path"),
    );
    let source = "fn main() {\r\n    let café = 1;\r\n    helper(café);\r\n}\r\nfn helper() {}\r\n";

    let targets = targets_for_source(&file, source);

    let cafe_targets: Vec<_> = targets
        .iter()
        .filter(|target| target.name() == "café")
        .collect();
    assert_eq!(cafe_targets.len(), 2);
    for target in cafe_targets {
        let offset = usize::try_from(target.offset().get()).expect("small fixture offset");
        assert_eq!(&source[offset..offset + "café".len()], "café");
    }
    let helper = targets
        .iter()
        .find(|target| target.name() == "helper")
        .expect("helper target");
    let offset = usize::try_from(helper.offset().get()).expect("small fixture offset");
    assert_eq!(&source[offset..offset + 6], "helper");
}

#[test]
fn code_card_targets_skip_keywords_literals_and_line_comments() {
    let file = FileId::new(
        RootId::new(),
        RelativePath::new("src/lib.rs").expect("fixture path"),
    );
    let targets = targets_for_source(&file, "fn run() { let value = 42; } // hidden\n");

    let names: Vec<_> = targets.iter().map(SymbolTarget::name).collect();
    assert_eq!(names, ["run", "value"]);
}

#[test]
fn capitalized_method_call_requests_callers_and_callees() {
    let file = FileId::new(RootId::new(), "service.go".parse().expect("путь"));
    let targets = targets_for_source(&file, "client.Execute(ctx)\n");
    assert_eq!(class_of(&targets, "Execute"), SymbolClass::Function);
}

#[test]
fn declaration_context_selects_function_type_and_variable_queries() {
    let file = FileId::new(
        RootId::new(),
        RelativePath::new("src/lib.rs").expect("fixture path"),
    );
    let targets = targets_for_source(&file, "struct Item;\nfn run() { let item = Item; }\n");

    assert_eq!(class_of(&targets, "Item"), SymbolClass::Type);
    assert_eq!(class_of(&targets, "run"), SymbolClass::Function);
    assert_eq!(class_of(&targets, "item"), SymbolClass::Variable);
}

fn targets_for_source(file: &FileId, source: &str) -> Vec<SymbolTarget> {
    let excerpt = SourceExcerpt::new(source);
    let offsets = line_start_offsets(source);
    excerpt
        .lines()
        .iter()
        .enumerate()
        .flat_map(|(line, spans)| {
            let offset = offsets.get(line).copied().unwrap_or(source.len());
            let text = spans
                .spans()
                .iter()
                .map(codeview_canvas::SourceSpan::text)
                .collect::<String>();
            line_tokens(file, spans, (&text, offset))
        })
        .filter_map(|token| token.target)
        .collect()
}

fn class_of(targets: &[crate::app::symbol_targets::SymbolTarget], name: &str) -> SymbolClass {
    targets
        .iter()
        .find(|target| target.name() == name)
        .expect("target class")
        .class()
}
