use std::{path::PathBuf, sync::Arc};

use crate::support::{Fixture, assert_success_locations, spawn_query};
use codeview_lsp::{
    Language, LaunchProfile, LspClient, LspError, PositionEncoding, QueryStatus, ServerState,
    TextSync,
};
use codeview_model::{DocumentRevision, RootRevision, SourceLocation};
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn lifecycle_and_versioned_documents_use_real_stdio() {
    let fixture = Fixture::new("full").await;
    let session = fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await
        .expect("connect");
    assert_eq!(
        session.capabilities().position_encoding(),
        PositionEncoding::Utf8
    );
    assert_eq!(session.capabilities().text_sync(), TextSync::Full);

    let opened = session
        .open(codeview_lsp::OpenDocument::new(
            fixture.file.clone(),
            "fn one() {}\n".into(),
            RootRevision::new(1),
        ))
        .await
        .expect("didOpen");
    assert_eq!(opened.version().get(), 1);
    let changed = session
        .change(codeview_lsp::ChangeDocument::new(
            fixture.file.clone(),
            "fn two() {}\n".into(),
            RootRevision::new(2),
        ))
        .await
        .expect("didChange");
    assert_eq!(changed.version().get(), 2);
    assert_eq!(
        changed.revision(),
        DocumentRevision::from_content(b"fn two() {}\n")
    );

    let query = fixture.query(codeview_lsp::QueryKind::Definition, 2);
    let outcome = session
        .query(query.clone(), &CancellationToken::new())
        .await;
    assert_eq!(outcome.context().query_id(), query.query_id());
    assert_eq!(outcome.context().root_revision(), RootRevision::new(2));
    assert_eq!(
        outcome.context().document_revision(),
        Some(changed.revision())
    );
    let locations = assert_success_locations(&outcome);
    assert_eq!(locations.len(), 2);
    match &locations[0] {
        SourceLocation::Workspace(location) => {
            assert_eq!(location.file(), &fixture.file);
            assert_eq!(location.range().start().get(), 3);
            assert_eq!(location.range().end().get(), 6);
        }
        other => panic!("expected workspace location, got {other:?}"),
    }
    match &locations[1] {
        SourceLocation::External(location) => assert_eq!(location.url(), &fixture.external_url),
        other => panic!("expected external location, got {other:?}"),
    }

    session.close(&fixture.file).await.expect("didClose");
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await
        .expect("shutdown");
    assert!(matches!(
        fixture
            .client
            .state(fixture.root_id, Language::Rust)
            .await
            .expect("state"),
        ServerState::Ready { .. }
    ));
}

#[tokio::test]
async fn unsupported_capability_is_not_empty_success() {
    let fixture = Fixture::new("limited").await;
    let session = fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await
        .expect("connect");
    session
        .open(codeview_lsp::OpenDocument::new(
            fixture.file.clone(),
            "fn one() {}\n".into(),
            RootRevision::new(1),
        ))
        .await
        .expect("didOpen");
    let outcome = session
        .query(
            fixture.query(codeview_lsp::QueryKind::References, 1),
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(
        outcome.status(),
        QueryStatus::Unsupported(codeview_lsp::Capability::References)
    ));
    session.close(&fixture.file).await.expect("didClose");
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await
        .expect("shutdown");
}

#[tokio::test]
async fn late_response_after_document_change_is_stale() {
    let mut fixture = Fixture::new("stale").await;
    let session = fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await
        .expect("connect");
    session
        .open(codeview_lsp::OpenDocument::new(
            fixture.file.clone(),
            "fn one() {}\n".into(),
            RootRevision::new(1),
        ))
        .await
        .expect("didOpen");
    let query = fixture.query(codeview_lsp::QueryKind::Definition, 1);
    let query_id = query.query_id();
    let pending = spawn_query(session.clone(), query, Arc::new(CancellationToken::new())).await;
    fixture.wait_for_request().await;
    session
        .change(codeview_lsp::ChangeDocument::new(
            fixture.file.clone(),
            "fn two() {}\n".into(),
            RootRevision::new(2),
        ))
        .await
        .expect("didChange");
    let outcome = pending.await.expect("query task");
    assert!(matches!(outcome.status(), QueryStatus::Stale));
    assert_eq!(outcome.context().query_id(), query_id);
    assert_eq!(outcome.context().root_revision(), RootRevision::new(1));
    session.close(&fixture.file).await.expect("didClose");
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await
        .expect("shutdown");
}

#[tokio::test]
async fn cancellation_is_sent_over_json_rpc() {
    let mut fixture = Fixture::new("cancel").await;
    let session = fixture
        .client
        .connect(fixture.root_id, Language::Rust)
        .await
        .expect("connect");
    session
        .open(codeview_lsp::OpenDocument::new(
            fixture.file.clone(),
            "fn one() {}\n".into(),
            RootRevision::new(1),
        ))
        .await
        .expect("didOpen");
    let cancellation = Arc::new(CancellationToken::new());
    let pending = spawn_query(
        session.clone(),
        fixture.query(codeview_lsp::QueryKind::Definition, 1),
        Arc::clone(&cancellation),
    )
    .await;
    fixture.wait_for_request().await;
    cancellation.cancel();
    let outcome = pending.await.expect("query task");
    assert!(matches!(outcome.status(), QueryStatus::Cancelled));
    session.close(&fixture.file).await.expect("didClose");
    fixture
        .client
        .shutdown(fixture.root_id, Language::Rust)
        .await
        .expect("shutdown");
}

#[tokio::test]
async fn explicit_python_profile_does_not_fall_back_to_another_server() {
    let temp = tempfile::tempdir().expect("корень проекта");
    let profile = LaunchProfile::new(
        Language::Python,
        PathBuf::from("codeview-nonexistent-custom-python-lsp"),
        Vec::new(),
    )
    .expect("профиль Python");
    let client = LspClient::new().with_profile(profile);
    let root = codeview_model::RootId::new();
    client
        .register_root(root, temp.path().to_owned())
        .await
        .expect("регистрация");

    let state = client
        .state(root, Language::Python)
        .await
        .expect("состояние Python");

    assert_eq!(state, ServerState::NotInstalled);
}

#[tokio::test]
async fn missing_server_reports_not_installed() {
    let temp = tempfile::tempdir().expect("temporary root");
    let profile = LaunchProfile::new(
        Language::Rust,
        PathBuf::from("/definitely/missing/codeview-language-server"),
        Vec::new(),
    )
    .expect("profile");
    let client = LspClient::new().with_profile(profile);
    let root = codeview_model::RootId::new();
    client
        .register_root(root, temp.path().to_path_buf())
        .await
        .expect("root");
    assert!(matches!(
        client.state(root, Language::Rust).await.expect("state"),
        ServerState::NotInstalled
    ));
    assert!(matches!(
        client.connect(root, Language::Rust).await,
        Err(LspError::NotInstalled(Language::Rust))
    ));
}
