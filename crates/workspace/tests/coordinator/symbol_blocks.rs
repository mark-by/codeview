use codeview_analysis::SymbolKind;

use super::{Fixture, TestError, TestExpect, settled};

const PATH: &str = "src/editor.rs";
const EDITOR: &[u8] = b"impl Editor { fn edit(&self) {} }";

#[tokio::test]
async fn warm_cache_preserves_nested_blocks() -> Result<(), TestError> {
    // Arrange: сохраняем снимок после первого открытия проекта.
    let fixture = Fixture::new()?;
    fixture.write(PATH, EDITOR)?;
    let coordinator = fixture.open().await?;
    let cold = settled(&coordinator).await?;
    let file = Fixture::file(&cold, PATH)?;
    assert_eq!(cold.cache_report().loaded(), 0);
    let [implementation, method] = cold.symbol_blocks(&file) else {
        return Err(TestError("ожидались impl и метод".into()));
    };
    assert_eq!(implementation.kind(), SymbolKind::Type);
    assert_eq!(method.kind(), SymbolKind::Method);
    coordinator
        .shutdown()
        .await
        .test_expect("закрытие проекта")?;

    // Act: открываем тот же проект с заполненным кэшем.
    let reopened = fixture.open().await?;
    let warm = settled(&reopened).await?;

    // Assert: загрузка зависимостей из кэша не меняет диапазоны.
    assert_eq!(warm.cache_report().loaded(), 1);
    assert_eq!(warm.symbol_blocks(&file), cold.symbol_blocks(&file));
    reopened.shutdown().await.test_expect("закрытие проекта")
}

#[tokio::test]
async fn failed_reanalysis_discards_only_changed_file_blocks() -> Result<(), TestError> {
    // Arrange: сохраняем снимок с двумя файлами.
    let fixture = Fixture::new()?;
    fixture.write(PATH, EDITOR)?;
    let other_path = "src/other.tsx";
    fixture.write(other_path, b"function View() { return <div/>; }")?;
    let coordinator = fixture.open().await?;
    let before = settled(&coordinator).await?;
    let file = Fixture::file(&before, PATH)?;
    let other = Fixture::file(&before, other_path)?;

    // Act: новая ревизия не декодируется как UTF-8.
    fixture.write(PATH, &[0xff, b'\n'])?;
    coordinator
        .reconcile_paths(std::slice::from_ref(file.path()))
        .await
        .test_expect("обновление файла")?;
    let after = settled(&coordinator).await?;

    // Assert: старый снимок сохраняет блоки, а новый не выдаёт устаревшие диапазоны.
    assert_eq!(before.symbol_blocks(&file).len(), 2);
    assert_eq!(after.symbol_blocks(&file), &[]);
    assert_eq!(before.symbol_blocks(&other).len(), 1);
    assert!(std::ptr::eq(
        before.symbol_blocks(&other),
        after.symbol_blocks(&other)
    ));
    coordinator.shutdown().await.test_expect("закрытие проекта")
}
