use codeview_model::RootId;
use codeview_persistence::WorkspaceRoot;

use super::*;

#[test]
fn workspace_file_restores_partial_and_empty_expansion_per_root() -> anyhow::Result<()> {
    // У всех проектов одинаковая структура. Третий проект свёрнут целиком.
    let storage = tempfile::tempdir()?;
    let [first, second, third] = [RootId::new(), RootId::new(), RootId::new()];
    let project = |id: RootId| -> anyhow::Result<WorkspaceRoot> {
        let path = storage.path().join(id.as_uuid().to_string());
        std::fs::create_dir(&path)?;
        Ok(WorkspaceRoot::new(id, path)?)
    };
    let mut settings = WorkspaceSettings::new(project(first)?);
    settings.add_root(project(second)?)?;
    settings.add_root(project(third)?)?;
    let mut original = ExpansionState::default();
    original.expand(FolderId::new(first, "src".parse()?));
    original.expand(FolderId::new(second, "docs".parse()?));
    let files = [first, second, third].map(|id| FileId::new(id, "src/lib.rs".parse().unwrap()));
    let path = storage.path().join("local.codeview");

    // Восстанавливаем раскрытие до появления docs в снимке.
    save_expansion(&mut settings, &original);
    settings.save_file(&path)?;
    let loaded = WorkspaceSettings::load_file(&path)?;
    let mut restored = ExpansionState::default();
    apply_snapshot_expansion(
        &mut restored,
        files.iter(),
        SnapshotExpansion::Restore(&loaded),
    );

    // Путь docs не переходит к первому проекту, src не раскрывается во втором и третьем.
    assert_eq!(restored, original);
    Ok(())
}

#[test]
fn secondary_without_saved_expansion_opens_all_ancestors() -> anyhow::Result<()> {
    // В старой записи есть раскрытие только для основного проекта.
    let first = WorkspaceRoot::new(RootId::new(), "/first-fixture".into())?;
    let second = RootId::new();
    let mut settings = WorkspaceSettings::new(first);
    settings.add_root(WorkspaceRoot::new(second, "/second-fixture".into())?)?;
    let file = FileId::new(second, "src/domain/lib.rs".parse()?);
    let mut restored = ExpansionState::default();

    // Открываем старую рабочую область.
    apply_snapshot_expansion(
        &mut restored,
        [&file].into_iter(),
        SnapshotExpansion::Restore(&settings),
    );

    // Сохраняем прежнее поведение для папок второго проекта.
    assert!(restored.is_expanded(&FolderId::new(second, "src".parse()?)));
    assert!(restored.is_expanded(&FolderId::new(second, "src/domain".parse()?)));
    Ok(())
}
