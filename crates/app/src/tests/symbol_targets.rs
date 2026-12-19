use std::{collections::HashSet, time::Instant};

use codeview_canvas::{CodeSide, SourceExcerpt};
use codeview_model::{FileId, RelativePath, RootId, SymbolSide};

use crate::app::{
    symbol_targets::{FragmentTargets, SymbolTarget, line_start_offsets, line_tokens},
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

#[test]
fn wrapped_identifier_fragments_share_the_full_selection_name() {
    let file = FileId::new(RootId::new(), "src/lib.rs".parse().expect("путь"));
    let name = "é".repeat(32_768);
    let source = format!("// строка\r\n\t{name}()\r\n");
    let excerpt = SourceExcerpt::new(&source);
    let line = excerpt.lines().get(1).expect("строка вызова");
    let base = excerpt.line_offset(1).expect("смещение строки");
    let name_start = 1;
    let fragment_bytes = 128;
    let mut targets = FragmentTargets::default();
    let started = Instant::now();
    let fragments: Vec<_> = (name_start..name_start + name.len())
        .step_by(fragment_bytes)
        .map(|start| targets.visible((&file, line, base, start..start + fragment_bytes), Some))
        .collect();
    let elapsed = started.elapsed();

    let mut names = HashSet::new();
    for (index, targets) in fragments.iter().enumerate() {
        let [hit] = targets.as_slice() else {
            panic!("Фрагмент должен содержать одну цель");
        };
        let target = &hit.target;
        assert_eq!(hit.range, 0..fragment_bytes);
        let part = (index != 0).then_some(name_start + index * fragment_bytes);
        assert_eq!(hit.part, part);
        assert_eq!(target.id().file(), &file);
        assert_eq!(target.class(), SymbolClass::Function);
        assert_eq!(target.offset().get() as usize, base + name_start);
        names.insert(target.name().as_ptr());
    }
    let shared_name_bytes = names.len() * name.len();
    eprintln!(
        "Фрагменты: {}. Байт в имени: {}. Байт в сохранённых копиях имени: {}. Время подготовки: {:?}.",
        fragments.len(),
        name.len(),
        shared_name_bytes,
        elapsed,
    );
    let first = fragments
        .first()
        .and_then(|targets| targets.first())
        .expect("первый фрагмент");
    assert_eq!(first.target.name(), name);
    assert_eq!(shared_name_bytes, name.len());
}

#[test]
fn base_fragment_keeps_the_identifier_start_and_targets_its_suffix() {
    let file = FileId::new(RootId::new(), "src/lib.rs".parse().expect("путь"));
    let excerpt = SourceExcerpt::new("// base\r\n\tcallé(Next)");
    let line = excerpt.lines().get(1).expect("строка вызова");
    let base = excerpt.line_offset(1).expect("смещение строки");
    let mut targets = FragmentTargets::default();
    let on_base = |target: SymbolTarget| target.on_side(CodeSide::Base);
    let split = "\tcall".len();
    let head = targets.visible((&file, line, base, 0..split), on_base);

    let tail = targets.visible((&file, line, base, split..line.text().len()), on_base);

    let ([head], [call, next]) = (head.as_slice(), tail.as_slice()) else {
        panic!("Ожидались вызов и следующий аргумент");
    };
    assert_eq!(call.range, 0.."é".len());
    assert_eq!(call.part, Some(split));
    assert_eq!(call.target.id().side(), SymbolSide::Base);
    assert_eq!(call.target.offset().get() as usize, base + "\t".len());
    assert_eq!(call.target.name(), "callé");
    assert_eq!(call.target.class(), SymbolClass::Function);
    assert_eq!(head.target, call.target);
    assert_eq!(next.range, "é(".len().."é(Next".len());
    assert_eq!(next.part, None);
    assert_eq!(next.target.name(), "Next");
    assert_eq!(next.target.class(), SymbolClass::Type);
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
                .map(codeview_canvas::SpanRef::text)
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
