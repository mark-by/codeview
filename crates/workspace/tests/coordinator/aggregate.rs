use std::sync::Arc;

use codeview_graph::NodeId;
use codeview_model::{RootId, RootRevision};
use codeview_persistence::{WorkspaceRoot, WorkspaceStore};
use codeview_workspace::{
    RevisionSnapshot, WorkspaceCoordinator, WorkspaceError, WorkspaceStatus, combine_snapshots,
};

use super::{Fixture, TestError, TestExpect, settled};

const PATH: &str = "src/lib.rs";
const REVISION: RootRevision = RootRevision::new(42);

#[tokio::test]
async fn child_keeps_its_id_and_ignore_policy_without_replacing_workspace() -> Result<(), TestError>
{
    // Arrange: оба проекта используют один каталог настроек приложения.
    let main = Fixture::new()?;
    let primary = main.open().await?;
    let store = WorkspaceStore::open(&main.directories).test_expect("хранилище")?;
    let before = store.load().test_expect("настройки основного проекта")?;
    let child = Fixture::new()?;
    child.write(".gitignore", b"src/\n")?;
    child.write(PATH, b"fn child() {}")?;
    let root =
        WorkspaceRoot::new(RootId::new(), child.root.clone()).test_expect("дочерний корень")?;

    // Act: в дочернем проекте не применяем .gitignore.
    let coordinator = WorkspaceCoordinator::open_root(&root, &main.directories, false)
        .await
        .test_expect("открытие дочернего проекта")?;
    let snapshot = settled(&coordinator).await?;

    // Assert: первый снимок уже использует сохранённый ID и локальные правила.
    assert_eq!(snapshot.root().id(), root.id());
    let id = Fixture::file(&snapshot, PATH)?;
    assert!(snapshot.source().get_file(&id).is_some());
    assert_eq!(
        store.load().test_expect("настройки после открытия")?,
        before
    );
    coordinator
        .shutdown()
        .await
        .test_expect("закрытие дочернего проекта")?;
    primary
        .shutdown()
        .await
        .test_expect("закрытие основного проекта")
}

async fn project(text: &[u8]) -> Result<Arc<RevisionSnapshot>, TestError> {
    let fixture = Fixture::new()?;
    fixture.write(PATH, text)?;
    let coordinator = fixture.open().await?;
    let snapshot = settled(&coordinator).await?;
    coordinator
        .shutdown()
        .await
        .test_expect("закрытие проекта")?;
    Ok(snapshot)
}

#[tokio::test]
async fn same_path_keeps_both_documents_symbols_and_layouts() -> Result<(), TestError> {
    // Arrange: пути совпадают, а тексты и блоки символов различаются.
    let first = project(b"fn first() {}").await?;
    let second = project(b"impl Second { fn run(&self) {} }").await?;
    let roots = [first, second];

    // Act: объединяем снимки без доступа к каталогам проектов.
    let combined = combine_snapshots(&roots, REVISION).test_expect("общий снимок")?;

    // Assert: оба файла доступны под исходными идентификаторами.
    assert_eq!(combined.root(), roots[0].root());
    assert_eq!(
        combined.roots(),
        &[roots[0].root().clone(), roots[1].root().clone()]
    );
    assert_eq!(combined.root_revision(), REVISION);
    let documents: std::collections::BTreeSet<_> = combined
        .source()
        .files()
        .map(|file| file.metadata().id())
        .collect();
    assert_eq!(documents.len(), 2);
    let graph = combined
        .graph()
        .static_graph()
        .test_expect("граф для canvas")?;
    for (root, blocks) in roots.iter().zip([1, 2]) {
        let id = Fixture::file(root, PATH)?;
        assert!(documents.contains(&id));
        assert!(combined.source().get(id.path()).is_none());
        assert_eq!(
            combined.root_revision_for(id.root()),
            Some(root.root_revision())
        );
        let source = combined.source().get_file(&id).test_expect("документ")?;
        assert!(std::ptr::eq(
            source,
            root.source().get(id.path()).test_expect("исходный файл")?
        ));
        assert_eq!(
            combined.inventory().get(&id),
            Some(&source.metadata().size())
        );
        assert!(graph.files().contains_key(&id));
        assert!(Arc::ptr_eq(
            combined
                .graph()
                .files()
                .get(&id)
                .test_expect("общий граф")?,
            root.graph().files().get(&id).test_expect("граф проекта")?
        ));
        assert_eq!(combined.symbol_blocks(&id).len(), blocks);
        assert!(std::ptr::eq(
            combined.symbol_blocks(&id),
            root.symbol_blocks(&id)
        ));
        let node = NodeId::File(id);
        assert!(combined.code_layout().rect(&node).is_some());
        assert!(combined.tree_map().rect(&node).is_some());
    }
    Ok(())
}

#[tokio::test]
async fn partial_root_preserves_healthy_root_and_reports_errors() -> Result<(), TestError> {
    // Arrange: один проект содержит некорректный UTF-8.
    let healthy = project(b"fn run() {}").await?;
    let broken = project(&[0xff]).await?;
    let id = Fixture::file(&healthy, PATH)?;

    // Act: ошибка анализа не должна отменять общую публикацию.
    let combined =
        combine_snapshots(&[healthy, Arc::clone(&broken)], REVISION).test_expect("снимок")?;

    // Assert: статус и ошибки доступны вместе с данными первого проекта.
    assert!(matches!(combined.status(), WorkspaceStatus::Partial { .. }));
    assert_eq!(
        combined.status_for(broken.root().id()),
        Some(broken.status())
    );
    assert_eq!(combined.failures().len(), 1);
    assert_eq!(combined.failures(), broken.failures());
    assert_eq!(combined.symbol_blocks(&id).len(), 1);
    Ok(())
}

#[tokio::test]
async fn duplicate_root_is_rejected_before_merging_files() -> Result<(), TestError> {
    // Arrange: один и тот же корень передан дважды.
    let root = project(b"fn run() {}").await?;
    let id = root.root().id();

    // Act: объединяем конфликтующие идентификаторы.
    let result = combine_snapshots(&[Arc::clone(&root), root], REVISION);

    // Assert: снимок с неоднозначным владельцем не публикуется.
    assert!(matches!(result, Err(WorkspaceError::DuplicateRoot(actual)) if actual == id));
    Ok(())
}
