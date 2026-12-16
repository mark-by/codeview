use super::lsp_workflow::run_query;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use codeview_lsp::{Language, QueryKind, QueryStatus, ServerState};
use codeview_model::{ByteOffset, FileId, RootId, RootRevision, SourceLocation, SymbolId};
use codeview_symbols::{QueryRevisions, SelectedSymbol, SelectionMode};

use crate::app::{
    lsp_workspace::LspWorkspace,
    symbols::{SymbolClass, SymbolController},
};

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "requires installed rust-analyzer"]
async fn rust_analyzer_preserves_missing_and_stale_lockfiles() {
    use codeview_lsp::LspError;
    use codeview_persistence::AppDirectories;

    for stale in [false, true] {
        let mut fixture = RealFixture::new(Language::Rust);
        let lockfile = fixture.root.join("Cargo.lock");
        if stale {
            add_local_dependency(&mut fixture);
        } else {
            std::fs::remove_file(lockfile).expect("fixture starts without a lockfile");
        }
        let before = fixture.tree();
        let directories = AppDirectories::from_roots(
            &fixture.temp.path().join("support"),
            &fixture.temp.path().join("cache"),
        );
        let opened = crate::app::runtime::open_workspace(Some(fixture.root.clone()), directories)
            .await
            .expect("open static workspace")
            .expect("workspace");
        let snapshot = opened
            .coordinator
            .wait_for_idle()
            .await
            .expect("static snapshot");
        let file = FileId::new(opened.coordinator.root().id(), fixture.file.path().clone());
        let result = opened
            .lsp
            .prepare_document(
                (file.clone(), Arc::from(fixture.source)),
                snapshot.root_revision(),
            )
            .await;
        if stale {
            let prepared = result.expect("rust-analyzer resolves using a private lockfile copy");
            let offset = fixture.source.find("leaf").expect("dependency call");
            let selected = SelectedSymbol::new(
                SymbolId::new(file.clone(), vec!["leaf".into()]).expect("symbol"),
                ByteOffset::new(u32::try_from(offset).expect("small source")),
            );
            let mut controller = SymbolController::default();
            controller.select(
                (selected.clone(), SymbolClass::Function),
                SelectionMode::Replace,
            );
            let outcome = run_query(
                &mut controller,
                prepared.session(),
                (
                    &selected,
                    QueryKind::Definition,
                    QueryRevisions::new(snapshot.root_revision(), prepared.revision()),
                ),
            )
            .await;
            let locations = successful_locations(&outcome);
            assert!(locations.iter().any(|location| matches!(
                location,
                SourceLocation::Workspace(location) if location.file().path().as_str() == "dep/src/lib.rs"
            )), "{locations:?}");
            prepared
                .session()
                .close(&file)
                .await
                .expect("close document");
            opened
                .lsp
                .shutdown(Language::Rust)
                .await
                .expect("shutdown server");
        } else {
            let error =
                result.expect_err("Rust analysis must not publish incomplete Cargo metadata");
            assert!(
                matches!(error.downcast_ref::<LspError>(), Some(LspError::RustWorkspaceUnavailable { message }) if message.contains("Cargo.lock")),
                "{error:#}"
            );
            assert!(matches!(
                opened.lsp.state(Language::Rust).await,
                Ok(ServerState::Failed { .. })
            ));
        }
        assert_eq!(
            fixture.tree(),
            before,
            "Rust changed fixture tree (stale: {stale})"
        );
        let latest = opened
            .coordinator
            .wait_for_idle()
            .await
            .expect("static snapshot after LSP attempt");
        let canvas =
            crate::app::runtime::prepare_snapshot(&latest).expect("static canvas remains usable");
        assert!(canvas.sources.contains_key(&file));
    }
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "requires installed rust-analyzer"]
async fn rust_analyzer_answers_selected_symbol_queries() {
    verify_server(Language::Rust).await;
}

#[tokio::test]
#[ignore = "requires installed gopls"]
async fn gopls_answers_selected_symbol_queries() {
    verify_server(Language::Go).await;
}

#[tokio::test]
#[ignore = "requires installed typescript-language-server"]
async fn typescript_language_server_answers_selected_symbol_queries() {
    verify_server(Language::TypeScript).await;
}

#[tokio::test]
#[ignore = "requires installed typescript-language-server"]
async fn javascript_answers_selected_symbol_queries() {
    verify_server(Language::JavaScript).await;
}

async fn verify_server(language: Language) {
    let fixture = RealFixture::new(language);
    let before = fixture.tree();
    let cache_dir = fixture.temp.path().join("cache");
    std::fs::create_dir(&cache_dir).expect("application cache");
    let lsp = LspWorkspace::open(fixture.root_id, fixture.root.clone(), &cache_dir)
        .await
        .expect("register real root");
    let root_revision = RootRevision::new(1);
    let prepared = lsp
        .prepare_document(
            (fixture.file.clone(), Arc::from(fixture.source)),
            root_revision,
        )
        .await
        .expect("connect and open real document");
    assert_eq!(
        lsp.state(language).await.expect("running state"),
        ServerState::Running
    );
    let selected = SelectedSymbol::new(
        SymbolId::new(fixture.file.clone(), vec!["helper".to_owned()]).expect("symbol"),
        fixture.offset(),
    );
    let mut controller = SymbolController::default();
    controller.select(
        (selected.clone(), SymbolClass::Function),
        SelectionMode::Replace,
    );

    for kind in [
        QueryKind::Definition,
        QueryKind::References,
        QueryKind::Callers,
        QueryKind::Callees,
    ] {
        let outcome = run_query(
            &mut controller,
            prepared.session(),
            (
                &selected,
                kind,
                QueryRevisions::new(root_revision, prepared.revision()),
            ),
        )
        .await;
        let locations = successful_locations(&outcome);
        if kind == QueryKind::Definition {
            assert!(!locations.is_empty(), "{language:?} definition is empty");
        }
    }
    assert_eq!(controller.state().overlay().answers().len(), 4);
    if language == Language::Rust {
        assert!(fixture.root.join("target/debug").is_dir());
    }

    prepared
        .session()
        .close(&fixture.file)
        .await
        .expect("close real document");
    lsp.shutdown(language).await.expect("shutdown real server");
    assert!(matches!(
        lsp.state(language).await.expect("ready state"),
        ServerState::Ready { .. }
    ));
    assert_eq!(fixture.tree(), before, "{language:?} changed fixture tree");
    if language == Language::Rust {
        assert!(fixture.root.join("target/debug").is_dir());
        assert!(
            cache_dir
                .read_dir()
                .expect("Каталог временных файлов Rust")
                .next()
                .is_none()
        );
    }
}

fn successful_locations(outcome: &codeview_lsp::QueryOutcome) -> &[SourceLocation] {
    match outcome.status() {
        QueryStatus::Success(locations) => locations,
        other => panic!("real query failed: {other:?}"),
    }
}

struct RealFixture {
    temp: tempfile::TempDir,
    root: PathBuf,
    root_id: RootId,
    file: FileId,
    source: &'static str,
}

impl RealFixture {
    fn new(language: Language) -> Self {
        let temp = tempfile::tempdir().expect("real server fixture");
        let root = temp.path().join("root");
        std::fs::create_dir_all(root.join("src")).expect("source directory");
        let (name, source) = fixture_source(language);
        std::fs::write(root.join("src").join(name), source).expect("write source");
        match language {
            Language::Rust => {
                std::fs::write(
                    root.join("Cargo.toml"),
                    "[package]\nname = \"codeviewfixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
                )
                .expect("Rust package manifest");
                std::fs::write(
                    root.join("Cargo.lock"),
                    "version = 4\n\n[[package]]\nname = \"codeviewfixture\"\nversion = \"0.1.0\"\n",
                )
                .expect("Rust package lockfile");
            }
            Language::Go => std::fs::write(
                root.join("go.mod"),
                "module example.com/codeviewfixture\n\ngo 1.22\n",
            )
            .expect("go module"),
            Language::TypeScript => std::fs::write(
                root.join("tsconfig.json"),
                "{\"compilerOptions\":{\"target\":\"ES2020\"},\"include\":[\"src\"]}\n",
            )
            .expect("TypeScript config"),
            Language::JavaScript => std::fs::write(
                root.join("jsconfig.json"),
                "{\"compilerOptions\":{\"checkJs\":true},\"include\":[\"src\"]}\n",
            )
            .expect("JavaScript config"),
            _ => {}
        }
        let root_id = RootId::new();
        let file = FileId::new(root_id, format!("src/{name}").parse().expect("source path"));
        Self {
            temp,
            root,
            root_id,
            file,
            source,
        }
    }

    fn offset(&self) -> ByteOffset {
        let offset = self.source.find("helper").expect("helper call offset");
        ByteOffset::new(u32::try_from(offset).expect("small real fixture"))
    }

    fn tree(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        read_tree(&self.root, &self.root)
    }
}

fn fixture_source(language: Language) -> (&'static str, &'static str) {
    match language {
        Language::Rust => (
            "lib.rs",
            "fn main() { helper(); }\nfn helper() { leaf(); }\nfn leaf() {}\n",
        ),
        Language::Go => (
            "main.go",
            "package main\n\nfunc main() { helper() }\nfunc helper() { leaf() }\nfunc leaf() {}\n",
        ),
        Language::TypeScript => (
            "main.ts",
            "function main(): void { helper(); }\nfunction helper(): void { leaf(); }\nfunction leaf(): void {}\n",
        ),
        Language::JavaScript => (
            "main.js",
            "function main() { helper(); }\nfunction helper() { leaf(); }\nfunction leaf() {}\n",
        ),
        _ => panic!("unsupported real fixture language {language:?}"),
    }
}

fn read_tree(root: &Path, current: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut tree = BTreeMap::new();
    for entry in current.read_dir().expect("read fixture directory") {
        let path = entry.expect("fixture entry").path();
        if current == root && path.ends_with("target") && root.join("Cargo.toml").is_file() {
            assert!(path.is_dir() && !path.is_symlink());
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .expect("fixture relative path")
            .to_path_buf();
        if path.is_dir() {
            tree.insert(relative, None);
            tree.extend(read_tree(root, &path));
        } else {
            tree.insert(
                relative,
                Some(std::fs::read(path).expect("fixture content")),
            );
        }
    }
    tree
}

fn add_local_dependency(fixture: &mut RealFixture) {
    std::fs::create_dir_all(fixture.root.join("dep/src")).expect("dependency directory");
    std::fs::write(
        fixture.root.join("dep/Cargo.toml"),
        "[package]\nname = \"localdep\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("dependency manifest");
    std::fs::write(fixture.root.join("dep/src/lib.rs"), "pub fn leaf() {}\n")
        .expect("dependency source");
    std::fs::write(
        fixture.root.join("Cargo.toml"),
        "[package]\nname = \"codeviewfixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\
         [dependencies]\nlocaldep = { path = \"dep\" }\n",
    )
    .expect("manifest with a new dependency");
    fixture.source = "fn main() { localdep::leaf(); }\n";
    std::fs::write(fixture.root.join("src/lib.rs"), fixture.source)
        .expect("source using the new dependency");
}
