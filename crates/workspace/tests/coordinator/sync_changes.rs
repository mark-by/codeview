use super::*;

const WATCH_TIMEOUT: Duration = Duration::from_secs(20);

async fn wait_for_store(coordinator: &WorkspaceCoordinator) -> Result<(), TestError> {
    let mut snapshots = coordinator.subscribe();
    tokio::time::timeout(WATCH_TIMEOUT, async {
        loop {
            let snapshot = snapshots.borrow_and_update().clone();
            let store = Fixture::file(&snapshot, "src/store.js")?;
            if matches!(snapshot.status(), WorkspaceStatus::Ready { .. })
                && dependency_target(&snapshot, "src/main.js")? == DependencyTarget::Resolved(store)
            {
                return Ok(());
            }
            snapshots
                .changed()
                .await
                .test_expect("канал снимков закрыт")?;
        }
    })
    .await
    .test_expect("зависимость не обновилась")?
}

#[tokio::test]
async fn pause_is_local_and_resume_applies_edits_without_another_write() -> Result<(), TestError> {
    // Arrange: два корня с одинаковой неразрешённой зависимостью.
    let first = Fixture::new()?;
    let second = Fixture::new()?;
    for fixture in [&first, &second] {
        fixture.write("src/main.js", b"import './store.js';\n")?;
    }
    let paused = first.open().await?;
    let active = second.open().await?;
    let initial = settled(&paused).await?;
    settled(&active).await?;

    // Act: записываем модуль в оба корня, но синхронизируем только второй.
    paused.set_sync_changes(false).test_expect("пауза")?;
    first.write("src/store.js", b"export const value = 1;\n")?;
    second.write("src/store.js", b"export const value = 2;\n")?;
    wait_for_store(&active).await?;

    // Assert: первый снимок не изменился. После включения доступны оба модуля.
    assert!(std::sync::Arc::ptr_eq(&initial, &paused.snapshot()));
    paused.set_sync_changes(true).test_expect("возобновление")?;
    assert_eq!(paused.snapshot().source().len(), 1);
    wait_for_store(&paused).await?;
    paused
        .shutdown()
        .await
        .test_expect("закрытие первого корня")?;
    active
        .shutdown()
        .await
        .test_expect("закрытие второго корня")
}

#[tokio::test]
async fn manual_rescan_updates_files_without_resuming_sync() -> Result<(), TestError> {
    // Arrange: автоматические обновления приостановлены.
    let fixture = Fixture::new()?;
    let coordinator = fixture.open().await?;
    settled(&coordinator).await?;
    coordinator.set_sync_changes(false).test_expect("пауза")?;
    fixture.write("src/manual.js", b"export const value = 1;\n")?;

    // Act: запрашиваем сканирование вручную.
    coordinator.rescan().await.test_expect("ручной запуск")?;
    let snapshot = settled(&coordinator).await?;

    // Assert: ручное сканирование нашло файл, следующая запись не запускает обновление.
    assert_eq!(snapshot.source().len(), 1);
    let mut snapshots = coordinator.subscribe();
    snapshots.borrow_and_update();
    fixture.write("src/later.js", b"export const value = 2;\n")?;
    assert!(
        tokio::time::timeout(Duration::from_secs(1), snapshots.changed())
            .await
            .is_err()
    );
    coordinator.shutdown().await.test_expect("закрытие корня")
}
