use std::{collections::BTreeMap, sync::Arc};

use codeview_graph::NodeId;
use codeview_model::{RelativePath, RootId, RootRevision};
use codeview_persistence::WorkspaceRoot;
use codeview_workspace::{CacheReport, WorkspaceStatus, combine_snapshots, revision_snapshot};

use super::{DependencyTarget, Fixture, TestError, TestExpect, dependency_target};

const MAIN: &str = "src/main.js";
const MODULE: &str = "src/module.js";
const REVISION: RootRevision = RootRevision::new(17);

fn path(name: &str) -> Result<RelativePath, TestError> {
    RelativePath::new(name).test_expect("относительный путь")
}

#[test]
fn partial_revision_keeps_binary_inventory_and_reports_invalid_source() -> Result<(), TestError> {
    // Arrange: двоичный файл не входит в граф, а исходник содержит ошибку UTF-8.
    let fixture = Fixture::new()?;
    let root = WorkspaceRoot::new(RootId::new(), fixture.root).test_expect("корень")?;
    let binary = "asset.bin";
    let files = BTreeMap::from([(path(MAIN)?, vec![0xff]), (path(binary)?, vec![0, 1])]);

    // Act: строим частичный снимок.
    let snapshot = revision_snapshot(root, files, REVISION).test_expect("частичная ревизия")?;

    // Assert: карта сохраняет ресурс, а диагностика указывает на исходник.
    let main = Fixture::file(&snapshot, MAIN)?;
    let asset = Fixture::file(&snapshot, binary)?;
    assert!(matches!(snapshot.status(), WorkspaceStatus::Partial { .. }));
    let [failure] = snapshot.failures() else {
        return Err(TestError("ожидалась одна ошибка анализа".into()));
    };
    assert_eq!(failure.file(), Some(&main));
    assert_eq!(snapshot.inventory().get(&asset), Some(&2));
    assert!(snapshot.source().get_file(&asset).is_none());
    assert!(snapshot.tree_map().rect(&NodeId::File(asset)).is_some());
    Ok(())
}

#[test]
fn empty_revision_keeps_root_without_live_files() -> Result<(), TestError> {
    // Arrange: рабочий каталог непустой.
    let fixture = Fixture::new()?;
    fixture.write(MAIN, b"const live = 1;")?;
    let root = WorkspaceRoot::new(RootId::new(), fixture.root).test_expect("корень")?;

    // Act: запрашиваем ревизию без файлов.
    let snapshot =
        revision_snapshot(root.clone(), BTreeMap::new(), REVISION).test_expect("пустая ревизия")?;

    // Assert: корень доступен без узлов и без повторного сканирования.
    assert_eq!(snapshot.root_revision_for(root.id()), Some(REVISION));
    assert!(matches!(snapshot.status(), WorkspaceStatus::Ready { .. }));
    assert!(snapshot.source().is_empty());
    assert!(snapshot.inventory().is_empty());
    assert!(snapshot.graph().files().is_empty());
    assert!(snapshot.code_layout().rects().is_empty());
    assert!(snapshot.tree_map().rects().is_empty());
    Ok(())
}

#[test]
fn history_uses_blob_content_and_excludes_live_only_files() -> Result<(), TestError> {
    // Arrange: рабочая копия содержит другой код и дополнительный файл.
    let fixture = Fixture::new()?;
    fixture.write(MAIN, b"const live = 1;")?;
    fixture.write(MODULE, b"export const current = 1;")?;
    let root = WorkspaceRoot::new(RootId::new(), fixture.root.clone()).test_expect("корень")?;
    let historical = b"import './module.js';\nfunction old() {}";
    let files = BTreeMap::from([(path(MAIN)?, historical.to_vec())]);

    // Act: в истории импортируемый файл отсутствует.
    let snapshot = revision_snapshot(root, files, REVISION).test_expect("снимок истории")?;

    // Assert: импорт не разрешается через диск, а рабочая копия не меняется.
    let main = Fixture::file(&snapshot, MAIN)?;
    let source = snapshot.source().get_file(&main).test_expect("исходник")?;
    assert_eq!(source.content().as_ref(), historical);
    assert_eq!(source.metadata().modified(), None);
    assert_eq!(snapshot.source().len(), 1);
    assert_eq!(snapshot.symbol_blocks(&main).len(), 1);
    assert_eq!(snapshot.cache_report(), CacheReport::default());
    assert_eq!(
        dependency_target(&snapshot, MAIN)?,
        DependencyTarget::Unresolved
    );
    let removed = Fixture::file(&snapshot, MODULE)?;
    assert!(!snapshot.inventory().contains_key(&removed));
    assert!(!snapshot.graph().files().contains_key(&removed));
    let live = std::fs::read(fixture.root.join(MAIN)).test_expect("рабочий файл")?;
    assert_eq!(live, b"const live = 1;");
    Ok(())
}

#[test]
fn combined_history_keeps_root_local_imports_and_symbols() -> Result<(), TestError> {
    // Arrange: на диске нет ни одного из двух проектов.
    let fixture = Fixture::new()?;
    let root =
        WorkspaceRoot::new(RootId::new(), fixture.root.join("first")).test_expect("корень")?;
    let other =
        WorkspaceRoot::new(RootId::new(), fixture.root.join("other")).test_expect("сосед")?;
    let files = BTreeMap::from([
        (path(MAIN)?, b"import './module.js';".to_vec()),
        (path(MODULE)?, b"export function run() {}".to_vec()),
    ]);
    let first = revision_snapshot(root, files, REVISION).test_expect("первый снимок")?;
    let module = Fixture::file(&first, MODULE)?;
    let node = NodeId::File(module.clone());
    assert!(first.code_layout().rect(&node).is_some());
    assert!(first.tree_map().rect(&node).is_some());
    let shadow = BTreeMap::from([(path(MODULE)?, b"// other".to_vec())]);
    let second = revision_snapshot(other, shadow, REVISION).test_expect("второй снимок")?;
    let roots = [Arc::new(first), Arc::new(second)];

    // Act: объединяем два снимка с одинаковыми путями модулей.
    let combined = combine_snapshots(&roots, RootRevision::new(18)).test_expect("общий снимок")?;

    // Assert: цель импорта и блок функции относятся к первому корню.
    assert_eq!(combined.root_revision_for(module.root()), Some(REVISION));
    assert_eq!(combined.symbol_blocks(&module).len(), 1);
    assert_eq!(combined.inventory().get(&module), Some(&24));
    assert_eq!(
        dependency_target(&combined, MAIN)?,
        DependencyTarget::Resolved(module)
    );
    Ok(())
}
