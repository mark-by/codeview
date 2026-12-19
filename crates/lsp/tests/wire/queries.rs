use super::support::{Fixture, success_locations};
use codeview_lsp::{Language, LspError, OpenDocument, PositionEncoding, QueryKind, QueryStatus};
use codeview_model::{
    ByteOffset, DocumentRevision, ExternalLocation, FileId, Location, RelativePath, RootRevision,
    SourceLocation, TextRange,
};
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn navigation_and_hierarchy_methods_map_to_locations() {
    let fixture = Fixture::new("full").await.expect("сервер");
    let session = fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await
        .expect("connect");
    session
        .open(OpenDocument::new(
            fixture.file.clone(),
            "fn one() {}\n".into(),
            RootRevision::new(1),
        ))
        .await
        .expect("didOpen");

    let cases = [
        (QueryKind::Definition, 2, false),
        (QueryKind::References, 1, false),
        (QueryKind::Implementation, 1, false),
        (QueryKind::TypeDefinition, 1, true),
        (QueryKind::Callers, 1, true),
        (QueryKind::Callees, 1, false),
        (QueryKind::Ancestors, 1, true),
        (QueryKind::Descendants, 1, false),
    ];
    for (kind, expected_len, external) in cases {
        let query = fixture.query(kind, 1);
        let outcome = session
            .query(query.clone(), &CancellationToken::new())
            .await;
        assert_eq!(outcome.context().query_id(), query.query_id());
        let locations = success_locations(&outcome).expect("ответ");
        assert!(outcome.call_sites().iter().all(Vec::is_empty));
        assert_eq!(locations.len(), expected_len, "query kind {kind:?}");
        let target = if external {
            locations.last()
        } else {
            locations.first()
        };
        match (target.expect("target location"), external) {
            (SourceLocation::External(location), true) => {
                assert_eq!(location.url(), &fixture.external_url);
            }
            (SourceLocation::Workspace(location), false) => {
                assert_eq!(location.file(), &fixture.file);
            }
            (actual, _) => panic!("unexpected location {actual:?}, external={external}"),
        }
    }

    session.close(&fixture.file).await.expect("didClose");
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await
        .expect("shutdown");
}

#[tokio::test]
async fn private_location_filter_keeps_workspace_targets_and_hides_scratch_paths() {
    // Тестовый сервер возвращает URI открытого файла и URI соседнего временного файла.
    let fixture = Fixture::new("full").await.expect("сервер");
    let session = fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await
        .unwrap();
    session
        .open(OpenDocument::new(
            fixture.file.clone(),
            "fn one() {}\n".into(),
            RootRevision::new(1),
        ))
        .await
        .unwrap();
    let cancellation = CancellationToken::new();

    // Применяем границу исторической сессии к обычному и иерархическому ответам.
    let mut definition = session
        .query(fixture.query(QueryKind::Definition, 1), &cancellation)
        .await;
    let mut callers = session
        .query(fixture.query(QueryKind::Callers, 1), &cancellation)
        .await;
    definition.omit_external_files_in(&fixture.cache);
    callers.omit_external_files_in(&fixture.cache);

    // Путь файла проекта остаётся логическим. Временная цель вызова удалена вместе с группой.
    let expected = SourceLocation::Workspace(Location::new(fixture.file, name(3).unwrap()));
    assert_eq!(success_locations(&definition).unwrap(), &[expected]);
    assert_eq!(success_locations(&callers).unwrap(), []);
    assert_eq!(callers.call_sites(), &[] as &[Vec<SourceLocation>]);
}

#[tokio::test]
async fn incoming_call_sites_use_the_callers_external_document() {
    let fixture = Fixture::new("utf16").await.expect("сервер");
    let external = fixture.external_url.to_file_path().unwrap();
    tokio::fs::write(external, CALLER).await.unwrap();

    let outcome = call_query(&fixture, QueryKind::Callers)
        .await
        .expect("запрос");

    let location = |start| {
        SourceLocation::External(ExternalLocation::new(
            fixture.external_url.clone(),
            name(start).expect("диапазон"),
            DocumentRevision::from_content(CALLER.as_bytes()),
        ))
    };
    assert_eq!(success_locations(&outcome).expect("ответ"), &[location(3)]);
    assert_eq!(outcome.call_sites(), &[vec![location(15), location(22)]]);
}

#[tokio::test]
async fn outgoing_call_sites_use_the_prepared_item_not_the_query_or_callee() {
    let fixture = Fixture::new("utf16").await.expect("сервер");
    let caller_path = "src/lib.rs.caller";
    let caller = FileId::new(fixture.root_id, RelativePath::new(caller_path).unwrap());
    tokio::fs::create_dir(fixture.root.join("src"))
        .await
        .unwrap();
    tokio::fs::write(fixture.root.join(caller_path), CALLER)
        .await
        .unwrap();

    let outcome = call_query(&fixture, QueryKind::Callees)
        .await
        .expect("запрос");

    let destination =
        SourceLocation::Workspace(Location::new(fixture.file, name(3).expect("диапазон")));
    let site = |start| {
        SourceLocation::Workspace(Location::new(
            caller.clone(),
            name(start).expect("диапазон"),
        ))
    };
    assert_eq!(success_locations(&outcome).expect("ответ"), &[destination]);
    assert_eq!(outcome.call_sites(), &[vec![site(15), site(22)]]);
}

const CALLER: &str = "fn two() {😀 one(); one(); }";

fn name(start: u32) -> Option<TextRange> {
    let end = start.checked_add(3)?;
    TextRange::new(ByteOffset::new(start), ByteOffset::new(end)).ok()
}

#[tokio::test]
async fn invalid_incoming_call_site_fails_instead_of_returning_partial_success() {
    let fixture = Fixture::new("utf16").await.expect("сервер");
    let outcome = call_query(&fixture, QueryKind::Callers)
        .await
        .expect("запрос");
    assert!(
        matches!(outcome.status(), QueryStatus::Failed(LspError::Position(_))),
        "{outcome:?}"
    );
}

async fn call_query(
    fixture: &Fixture,
    kind: QueryKind,
) -> Result<codeview_lsp::QueryOutcome, LspError> {
    let session = fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await?;
    session
        .open(OpenDocument::new(
            fixture.file.clone(),
            "fn one() {}\n".into(),
            RootRevision::new(1),
        ))
        .await?;
    let outcome = session
        .query(fixture.query(kind, 1), &CancellationToken::new())
        .await;
    session.close(&fixture.file).await?;
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await?;
    Ok(outcome)
}

#[tokio::test]
async fn negotiated_utf16_round_trips_emoji_position() {
    let fixture = Fixture::new("utf16").await.expect("сервер");
    let session = fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await
        .expect("connect");
    assert_eq!(
        session.capabilities().position_encoding(),
        PositionEncoding::Utf16
    );
    session
        .open(OpenDocument::new(
            fixture.file.clone(),
            "fn 😀() {}\n".into(),
            RootRevision::new(1),
        ))
        .await
        .expect("didOpen");
    let query = fixture
        .query(QueryKind::Definition, 1)
        .with_offset(codeview_model::ByteOffset::new(7));
    let outcome = session.query(query, &CancellationToken::new()).await;
    let locations = success_locations(&outcome).expect("ответ");
    let Some(SourceLocation::Workspace(location)) = locations.first() else {
        panic!("Ожидалась локальная позиция, получены {locations:?}");
    };
    assert_eq!(location.range().start().get(), 7);
    assert_eq!(location.range().end().get(), 7);
    session.close(&fixture.file).await.expect("didClose");
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await
        .expect("shutdown");
}

#[tokio::test]
async fn already_cancelled_query_does_not_emit_request() {
    let fixture = Fixture::new("full").await.expect("сервер");
    let session = fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await
        .expect("connect");
    session
        .open(OpenDocument::new(
            fixture.file.clone(),
            "fn one() {}\n".into(),
            RootRevision::new(1),
        ))
        .await
        .expect("didOpen");
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    let outcome = session
        .query(fixture.query(QueryKind::Definition, 1), &cancellation)
        .await;
    assert!(matches!(outcome.status(), QueryStatus::Cancelled));
    session.close(&fixture.file).await.expect("didClose");
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await
        .expect("shutdown");
}

#[tokio::test]
async fn unopened_document_returns_failed_outcome() {
    let fixture = Fixture::new("full").await.expect("сервер");
    let session = fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await
        .expect("connect");

    let outcome = session
        .query(
            fixture.query(QueryKind::Definition, 1),
            &CancellationToken::new(),
        )
        .await;

    assert!(matches!(
        outcome.status(),
        QueryStatus::Failed(LspError::DocumentNotOpen(file)) if file == &fixture.file
    ));
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await
        .expect("shutdown");
}
