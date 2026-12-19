use super::*;
use codeview_workspace::OperationStage;

const TIMEOUT: Duration = Duration::from_secs(20);

#[tokio::test]
async fn rescan_supersedes_queued_operations_but_keeps_latest_rules() -> Result<(), TestError> {
    // Arrange: два файла, к которым применяются разные наборы исключений.
    let fixture = Fixture::new()?;
    fixture.write("first.js", b"export {};")?;
    fixture.write("last.js", b"export {};")?;
    let coordinator = fixture.open().await?;
    settled(&coordinator).await?;

    // Act: не уступаем управление writer между постановками команд.
    coordinator
        .set_indexing(true, vec!["first.js".into()])
        .test_expect("первая маска")?;
    coordinator
        .set_indexing(true, vec!["last.js".into()])
        .test_expect("новая маска")?;
    let operation = coordinator.rescan().await.test_expect("повтор")?;
    let snapshot = settled(&coordinator).await?;

    // Assert: только завершающий обход владеет снимком с последними правилами.
    assert_eq!(snapshot.status(), &WorkspaceStatus::Ready { operation });
    assert_eq!(snapshot.source().len(), 1);
    let first = Fixture::file(&snapshot, "first.js")?;
    assert!(snapshot.source().get_file(&first).is_some());
    coordinator.shutdown().await.test_expect("закрытие")
}

#[tokio::test]
async fn changed_patterns_match_clean_open_and_keep_unaffected_graph() -> Result<(), TestError> {
    // Arrange: игнорируемый модуль и исключённый каталог меняются местами.
    let fixture = Fixture::new()?;
    fixture.write(".gitignore", b"src/store.js\n")?;
    fixture.write("src/main.js", b"import './store.js';")?;
    fixture.write("src/store.js", b"export {};")?;
    fixture.write("other.js", b"export {};")?;
    fixture.write("generated/deep/output.js", b"export {};")?;
    fixture.write("src/a.tmp", b"text")?;
    let coordinator = fixture.open().await?;
    let initial = settled(&coordinator).await?;
    let other = Fixture::file(&initial, "other.js")?;
    let patterns = vec!["generated".to_owned(), "**/*.tmp".to_owned()];

    // Act: меняем оба правила одной командой.
    coordinator
        .set_indexing(false, patterns.clone())
        .test_expect("правила")?;
    let changed = settled(&coordinator).await?;
    let clean = WorkspaceCoordinator::open_root_with_indexing(
        initial.root(),
        &fixture.directories,
        (false, patterns),
    )
    .await
    .test_expect("открытие с масками")?;
    let rebuilt = settled(&clean).await?;

    // Assert: состав файлов и связи совпадают, неизменённый модуль не пересобран.
    assert_eq!(changed.inventory().len(), 4);
    assert_eq!(changed.inventory(), rebuilt.inventory());
    assert_eq!(changed.graph().files(), rebuilt.graph().files());
    assert_eq!(changed.tree_map().rects(), rebuilt.tree_map().rects());
    assert!(std::sync::Arc::ptr_eq(
        initial
            .graph()
            .files()
            .get(&other)
            .test_expect("исходный модуль")?,
        changed
            .graph()
            .files()
            .get(&other)
            .test_expect("сохранённый модуль")?,
    ));
    assert_eq!(
        dependency_target(&changed, "src/main.js")?,
        DependencyTarget::Resolved(Fixture::file(&changed, "src/store.js")?)
    );
    assert!(
        coordinator
            .set_indexing(true, vec!["[".to_owned()])
            .is_err()
    );
    assert!(std::sync::Arc::ptr_eq(&changed, &coordinator.snapshot()));
    clean
        .shutdown()
        .await
        .test_expect("закрытие чистого индекса")?;
    coordinator.shutdown().await.test_expect("закрытие")
}

#[tokio::test]
async fn paused_reconcile_and_resumed_watcher_exclude_descendants() -> Result<(), TestError> {
    // Arrange: исключаем вложенный файл и корневую папку. Watcher приостановлен.
    let fixture = Fixture::new()?;
    let coordinator = fixture.open().await?;
    settled(&coordinator).await?;
    coordinator.set_sync_changes(false).test_expect("пауза")?;
    coordinator
        .set_indexing(
            true,
            vec!["**/generated".into(), "*_gen.go".into(), "/mock/".into()],
        )
        .test_expect("маски")?;
    settled(&coordinator).await?;
    let excluded = [
        "root_gen.go",
        "src/deep/out_gen.go",
        "mock/deep/item.go",
        "src/generated/output.go",
    ];
    let paths = excluded
        .iter()
        .map(|&path| RelativePath::new(path).test_expect("путь"))
        .collect::<Result<Vec<_>, _>>()?;
    for &path in &excluded {
        fixture.write(path, b"package example")?;
    }
    coordinator
        .reconcile_paths(&paths)
        .await
        .test_expect("сверка")?;
    let paused = settled(&coordinator).await?;
    assert!(paused.inventory().is_empty());
    assert!(paused.source().is_empty());

    // Act: накапливаем изменения в обоих каталогах и возобновляем наблюдение.
    let mut snapshots = coordinator.subscribe();
    for path in excluded {
        fixture.write(path, b"package example\nconst value = 2")?;
    }
    let kept = "src/mock/live.go";
    fixture.write(kept, b"package example")?;
    coordinator
        .set_sync_changes(true)
        .test_expect("возобновление")?;
    let live = Fixture::file(&paused, kept)?;
    let resumed = tokio::time::timeout(
        TIMEOUT,
        snapshots.wait_for(|s| s.status().is_terminal() && s.inventory().contains_key(&live)),
    )
    .await
    .test_expect("ожидание watcher")?
    .test_expect("канал")?
    .clone();

    // Assert: в обоих наборах остался только разрешённый файл.
    assert_eq!(resumed.inventory().len(), 1);
    assert_eq!(resumed.graph().files().len(), 1);
    assert!(resumed.source().get_file(&live).is_some());
    coordinator.shutdown().await.test_expect("закрытие")
}

#[tokio::test]
async fn cancelling_analysis_keeps_last_complete_revision() -> Result<(), TestError> {
    // Arrange: проверяем отмену после чтения файлов, а не до запуска задачи.
    let fixture = Fixture::new()?;
    fixture.write("main.js", b"import './generated/0.js';")?;
    fixture.write(".gitignore", b"generated/\n")?;
    for i in 0..128 {
        fixture.write(&format!("generated/{i}.js"), b"export const value = 1;")?;
    }
    let coordinator = fixture.open().await?;
    let initial = settled(&coordinator).await?;
    coordinator.set_sync_changes(false).test_expect("пауза")?;
    let mut snapshots = coordinator.subscribe();

    // Act: прерываем анализ новых модулей.
    let id = coordinator
        .set_skip_gitignore(false)
        .test_expect("анализ")?;
    tokio::time::timeout(TIMEOUT, snapshots.wait_for(|s| {
        matches!(s.status(), WorkspaceStatus::Loading(p) if p.stage() == OperationStage::Analyzing)
    })).await.test_expect("ожидание анализа")?.test_expect("канал")?;
    assert_eq!(coordinator.cancel_current(), Some(id));
    let cancelled = settled(&coordinator).await?;

    // Assert: старый граф и исходники соответствуют одной ревизии.
    assert_eq!(
        cancelled.status(),
        &WorkspaceStatus::Cancelled { operation: id }
    );
    assert_eq!(cancelled.root_revision(), initial.root_revision());
    assert_eq!(cancelled.source().len(), initial.source().len());
    assert_eq!(cancelled.graph().files(), initial.graph().files());
    assert_eq!(cancelled.inventory(), initial.inventory());
    // Следующее точечное событие не должно применять отменённую политику.
    let path = RelativePath::new("main.js").test_expect("основной модуль")?;
    coordinator
        .reconcile_paths(&[path])
        .await
        .test_expect("сверка")?;
    let next = settled(&coordinator).await?;
    assert_eq!(next.source().len(), initial.source().len());
    assert_eq!(next.graph().files(), initial.graph().files());
    coordinator.shutdown().await.test_expect("закрытие")
}

#[cfg(unix)]
#[tokio::test]
async fn retry_after_partial_reconcile_recovers_earlier_change() -> Result<(), TestError> {
    // Arrange: первый путь изменился, второй превышает предел имени файла.
    let fixture = Fixture::new()?;
    fixture.write("a.js", b"export {};")?;
    let coordinator = fixture.open().await?;
    let initial = settled(&coordinator).await?;
    coordinator.set_sync_changes(false).test_expect("пауза")?;
    fixture.write("a.js", b"import './missing.js';")?;
    let first = RelativePath::new("a.js").test_expect("первый путь")?;
    let invalid = RelativePath::new(&"z".repeat(1024)).test_expect("длинный путь")?;

    // Act: после ошибки повторяем чтение с диска.
    coordinator
        .reconcile_paths(&[first, invalid])
        .await
        .test_expect("сверка")?;
    let failed = settled(&coordinator).await?;
    assert!(matches!(failed.status(), WorkspaceStatus::Failed { .. }));
    assert_eq!(failed.graph().files(), initial.graph().files());
    coordinator.rescan().await.test_expect("повтор")?;
    let retried = settled(&coordinator).await?;

    // Assert: повтор обработал изменение, которое прерванная сверка не опубликовала.
    assert_eq!(
        dependency_target(&retried, "a.js")?,
        DependencyTarget::Unresolved
    );
    coordinator.shutdown().await.test_expect("закрытие")
}
