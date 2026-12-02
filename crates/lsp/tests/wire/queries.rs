use crate::support::{Fixture, assert_success_locations};
use codeview_lsp::{Language, LspError, OpenDocument, PositionEncoding, QueryKind, QueryStatus};
use codeview_model::{RootRevision, SourceLocation};
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn navigation_and_hierarchy_methods_map_to_locations() {
    let fixture = Fixture::new("full").await;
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
        let locations = assert_success_locations(&outcome);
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
async fn negotiated_utf16_round_trips_emoji_position() {
    let fixture = Fixture::new("utf16").await;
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
    let locations = assert_success_locations(&outcome);
    match &locations[0] {
        SourceLocation::Workspace(location) => {
            assert_eq!(location.range().start().get(), 7);
            assert_eq!(location.range().end().get(), 7);
        }
        other => panic!("expected workspace location, got {other:?}"),
    }
    session.close(&fixture.file).await.expect("didClose");
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await
        .expect("shutdown");
}

#[tokio::test]
async fn already_cancelled_query_does_not_emit_request() {
    let fixture = Fixture::new("full").await;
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
    let fixture = Fixture::new("full").await;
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
