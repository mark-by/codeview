use codeview_analysis::{AnalysisInput, AnalyzerRegistry, Language, SymbolKind};

use super::*;

const TEXT: &str = "// пример\r\nfn call() { A::run(); }\r\nimpl A { fn run() {} }\r\nfn dup() {}\r\nfn dup() {}\r\n";

fn file() -> FileId {
    FileId::new(RootId::new(), "src/я #1.rs".parse().expect("путь"))
}

fn links(file: &FileId, body: &str) -> Vec<Link> {
    let input = AnalysisInput::new(file.clone(), Language::Rust, TEXT.to_owned());
    let delta = AnalyzerRegistry::new()
        .expect("анализатор")
        .analyze(&input)
        .expect("объявления");
    let blocks = delta.symbol_blocks();
    let source = SourceExcerpt::new(TEXT).with_blocks(blocks.iter().map(|block| {
        let callable = matches!(block.kind(), SymbolKind::Function | SymbolKind::Method);
        (block.range(), block.name_range(), callable)
    }));
    resolve(body, |id| {
        (id == file).then_some(Document {
            text: TEXT,
            source: &source,
            blocks,
        })
    })
}

fn target(file: &FileId, fragment: &str) -> Option<Target> {
    let body = markdown_link("код", file, Some(fragment));
    let [link] = links(file, &body).try_into().expect("одна ссылка");
    link.target
}

fn location(file: &FileId, fragment: &str) -> Location {
    let start = u32::try_from(TEXT.rfind(fragment).expect("текст")).expect("начало");
    let length = u32::try_from(fragment.len()).expect("длина");
    let end = start.checked_add(length).expect("конец");
    let range = TextRange::new(ByteOffset::new(start), ByteOffset::new(end)).expect("диапазон");
    Location::new(file.clone(), range)
}

#[test]
fn markdown_spans_cover_only_the_two_code_links() {
    // Arrange: подпись содержит скобки и обратную косую черту.
    let file = file();
    let label = r"код \[A]\\тест";
    let first = markdown_link(label, &file, None);
    let second = markdown_link("строка", &file, Some("L2"));
    let body = format!("До {first} и [сайт](https://example.org) {second}.");

    // Act: разбираем обе ссылки внутри предложения.
    let [a, b] = links(&file, &body).try_into().expect("две ссылки");

    // Assert: диапазоны включают разметку и не захватывают соседний текст.
    assert_eq!(body.get(a.span), Some(first.as_str()));
    assert_eq!(a.label, label);
    assert_eq!(a.target, Some(Target::File(file.clone())));
    assert_eq!(body.get(b.span), Some(second.as_str()));
    assert_eq!(
        b.target,
        Some(Target::Line(location(&file, "fn call() { A::run(); }")))
    );
}

#[test]
fn malformed_markdown_does_not_consume_the_next_external_code_link() {
    // Arrange: агент передал адрес с закодированным разделителем каталогов.
    let file = file();
    let root = file.root();
    let url = format!("codeview://{}/src%2F%D1%8F%20%231.rs#L1", root.as_uuid());
    let body = format!(r"\[текст]({url}) [ошибка]({url} [начало]({url})");

    // Act: разбираем текст без генератора ссылок приложения.
    let [link] = links(&file, &body).try_into().expect("одна ссылка");

    // Assert: активна только последняя ссылка.
    assert_eq!(link.label, "начало");
    assert_eq!(
        link.target,
        Some(Target::Line(location(&file, "// пример")))
    );
}

#[test]
fn line_range_includes_last_line_but_not_its_crlf() {
    // Arrange: перед диапазоном есть кириллица.
    let file = file();
    let expected = location(&file, "fn call() { A::run(); }\r\nimpl A { fn run() {} }");

    // Act: запрашиваем две строки.
    let actual = target(&file, "L2-L3");

    // Assert: сохраняем внутренний перенос.
    assert_eq!(actual, Some(Target::Line(expected)));
}

#[test]
fn qualified_method_points_to_declaration_after_call() {
    let file = file();
    let Some(Target::Symbol(declaration)) = target(&file, "symbol=A.run") else {
        panic!("Не найдено объявление A.run");
    };
    assert_eq!(declaration, location(&file, "run"));
    assert!(declaration.range().start().get() as usize > TEXT.find("impl A").unwrap());
}

#[test]
fn invalid_or_ambiguous_fragments_disable_navigation() {
    // Arrange: дубликат, неполное имя, неверные границы и синтаксис.
    let file = file();
    for fragment in [
        "symbol=dup",
        "symbol=run",
        "symbol=B.run",
        "symbol=",
        "symbol=A..run",
        "L0",
        "L6",
        "L3-L2",
        "L1-L7",
        "L1-2",
        "L+1",
        "L999999999999999999999",
        "",
        "x",
    ] {
        // Act: проверяем ссылку в существующем файле.
        let actual = target(&file, fragment);

        // Assert: не переходим на файл вместо отсутствующей цели.
        assert_eq!(actual, None, "{fragment}");
    }
}

#[test]
fn wrong_root_never_falls_back_to_a_loaded_file() {
    // Arrange: второй корень содержит одноимённый файл.
    let loaded = file();
    let other = markdown_link("другой", &file(), None);

    // Act: в текущем корне есть такой же относительный путь.
    let [link] = links(&loaded, &other).try_into().expect("одна ссылка");

    // Assert: ссылка на другой корень недоступна.
    assert_eq!(link.target, None);
}

#[test]
fn malformed_addresses_are_rejected_before_document_lookup() {
    // Arrange: абсолютные пути, неоднозначная нормализация и повреждённая кодировка.
    let root = RootId::new();
    let uuid = root.as_uuid();
    let paths = [
        "/src/a",
        "C%3A/src/a",
        "%2E%2E/a",
        "%FF",
        "src/%",
        "a//b",
        "a%5Cb",
        "",
    ];
    let body = paths
        .map(|path| format!("[нет](codeview://{uuid}/{path})"))
        .join(" ");

    // Act: разбираем все адреса в одной заметке.
    let requested = std::cell::Cell::new(false);
    let result = resolve(&body, |_| {
        requested.set(true);
        None
    });

    // Assert: подписи остаются, переходы отключены.
    assert!(!requested.get());
    assert_eq!(result.len(), paths.len());
    assert!(result.iter().all(|link| link.target.is_none()));
}
