use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
};

use codeview_model::{FileId, RelativePath, RootId, SymbolId, SymbolSide};
use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

use super::{WorkspaceMode, WorkspaceSettings, roots::RootDisplay};
use crate::{Camera, ExpansionState, FileTreeState, PersistenceError, WorkspaceFilters};

/// Стабильный идентификатор вида. Переименование не меняет его.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SavedViewId(Uuid);

impl fmt::Display for SavedViewId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// Выделение на холсте без содержимого файлов.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ViewSelection {
    /// Выбранные файлы.
    pub files: Vec<FileId>,
    /// Выбранные папки с путями относительно своих корней.
    pub folders: Vec<(RootId, RelativePath)>,
    /// Выбранные объявления.
    #[serde(deserialize_with = "read_saved_symbols")]
    pub symbols: Vec<SymbolId>,
}

fn read_saved_symbols<'de, D: Deserializer<'de>>(reader: D) -> Result<Vec<SymbolId>, D::Error> {
    Vec::<SymbolId>::deserialize(reader)?
        .into_iter()
        .map(|symbol| match symbol.path().split_first() {
            Some((prefix, path))
                if symbol.side() == SymbolSide::Current
                    && prefix == "Git base"
                    && !path.is_empty() =>
            {
                SymbolId::new(symbol.file().clone(), path.to_vec())
                    .map(|id| id.with_side(SymbolSide::Base))
                    .map_err(serde::de::Error::custom)
            }
            _ => Ok(symbol),
        })
        .collect()
}

impl ViewSelection {
    /// Собирает выделение из файлов, папок и объявлений на холсте.
    pub const fn new(
        files: Vec<FileId>,
        folders: Vec<(RootId, RelativePath)>,
        symbols: Vec<SymbolId>,
    ) -> Self {
        Self {
            files,
            folders,
            symbols,
        }
    }
}

/// Именованный снимок холста.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedView {
    id: SavedViewId,
    name: String,
    snapshot: Arc<Snapshot>,
}

impl SavedView {
    /// Возвращает идентификатор вида.
    pub const fn id(&self) -> SavedViewId {
        self.id
    }

    /// Возвращает имя вида.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Возвращает сохранённое положение камеры и масштаб.
    pub fn camera(&self) -> Camera {
        self.snapshot.camera
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Snapshot {
    mode: WorkspaceMode,
    camera: Camera,
    filters: WorkspaceFilters,
    roots: BTreeMap<RootId, RootView>,
    selection: ViewSelection,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct RootView {
    display: RootDisplay,
    expansion: Option<ExpansionState>,
    file_tree: FileTreeState,
}

impl Snapshot {
    fn capture(settings: &WorkspaceSettings, selection: ViewSelection) -> Self {
        let roots = settings.roots.records().map(|record| {
            let view = RootView {
                display: record.options.display,
                expansion: record.expansion.clone(),
                file_tree: record.file_tree.clone(),
            };
            (record.root.id(), view)
        });
        Self {
            mode: settings.mode(),
            camera: settings.camera(),
            filters: settings.filters().clone(),
            roots: roots.collect(),
            selection,
        }
    }

    fn restore(&self, settings: &mut WorkspaceSettings) -> ViewSelection {
        settings.set_mode(self.mode);
        settings.set_camera(self.camera);
        settings.filters_mut().clone_from(&self.filters);
        let mut available = BTreeSet::new();
        for record in settings.roots.records_mut() {
            let id = record.root.id();
            if let Some(view) = self.roots.get(&id) {
                available.insert(id);
                record.options.display = view.display;
                record.expansion.clone_from(&view.expansion);
                record.file_tree.clone_from(&view.file_tree);
            }
        }
        let mut selected = self.selection.clone();
        selected
            .files
            .retain(|file| available.contains(&file.root()));
        selected.folders.retain(|(id, _)| available.contains(id));
        selected
            .symbols
            .retain(|symbol| available.contains(&symbol.file().root()));
        selected
    }
}

// При перемещении камеры копии настроек используют один список снимков.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Vec<SavedView>")]
pub(super) struct SavedViews(Vec<SavedView>);

fn validate_name(name: &str) -> Result<(), PersistenceError> {
    if name.trim().is_empty() {
        return Err(PersistenceError::WorkspaceData("пустое имя вида"));
    }
    Ok(())
}

impl TryFrom<Vec<SavedView>> for SavedViews {
    type Error = PersistenceError;

    fn try_from(views: Vec<SavedView>) -> Result<Self, Self::Error> {
        let mut ids = BTreeSet::new();
        for view in &views {
            validate_name(view.name())?;
            if !ids.insert(view.id()) {
                return Err(PersistenceError::WorkspaceData(
                    "повтор идентификатора вида",
                ));
            }
        }
        Ok(Self(views))
    }
}

impl SavedViews {
    fn locate(&self, id: SavedViewId) -> Result<(usize, &SavedView), PersistenceError> {
        self.0
            .iter()
            .enumerate()
            .find(|(_, view)| view.id == id)
            .ok_or(PersistenceError::WorkspaceData("вид не найден"))
    }

    fn edit(&mut self, id: SavedViewId) -> Result<&mut SavedView, PersistenceError> {
        self.0
            .iter_mut()
            .find(|view| view.id == id)
            .ok_or(PersistenceError::WorkspaceData("вид не найден"))
    }

    fn push(&mut self, name: String, snapshot: Arc<Snapshot>) -> SavedViewId {
        let id = SavedViewId(Uuid::now_v7());
        self.0.push(SavedView { id, name, snapshot });
        id
    }
}

impl WorkspaceSettings {
    fn saved_views_mut(&mut self) -> &mut SavedViews {
        Arc::make_mut(&mut self.view.saved_views)
    }

    /// Возвращает виды в порядке создания.
    pub fn saved_views(&self) -> &[SavedView] {
        &self.view.saved_views.0
    }

    /// Сохраняет текущий вид и выделение.
    ///
    /// # Errors
    /// Отклоняет пустое имя.
    pub fn save_view(
        &mut self,
        name: String,
        selection: ViewSelection,
    ) -> Result<SavedViewId, PersistenceError> {
        validate_name(&name)?;
        let snapshot = Arc::new(Snapshot::capture(self, selection));
        Ok(self.saved_views_mut().push(name, snapshot))
    }

    /// Заменяет снимок, сохраняя имя и идентификатор.
    ///
    /// # Errors
    /// Возвращает ошибку, если вида нет.
    pub fn update_view(
        &mut self,
        id: SavedViewId,
        selection: ViewSelection,
    ) -> Result<(), PersistenceError> {
        self.saved_views_mut().edit(id)?.snapshot = Arc::new(Snapshot::capture(self, selection));
        Ok(())
    }

    /// Меняет имя без обновления снимка.
    ///
    /// # Errors
    /// Отклоняет пустое имя или неизвестный вид.
    pub fn rename_view(&mut self, id: SavedViewId, name: String) -> Result<(), PersistenceError> {
        validate_name(&name)?;
        self.saved_views_mut().edit(id)?.name = name;
        Ok(())
    }

    /// Создаёт независимую копию сохранённого вида.
    ///
    /// # Errors
    /// Возвращает ошибку, если вида нет.
    pub fn duplicate_view(&mut self, id: SavedViewId) -> Result<SavedViewId, PersistenceError> {
        let (_, view) = self.view.saved_views.locate(id)?;
        let name = format!("{} (copy)", view.name);
        let snapshot = Arc::clone(&view.snapshot);
        Ok(self.saved_views_mut().push(name, snapshot))
    }

    /// Удаляет вид без изменения холста.
    ///
    /// # Errors
    /// Возвращает ошибку, если вида нет.
    pub fn remove_view(&mut self, id: SavedViewId) -> Result<(), PersistenceError> {
        let (index, _) = self.view.saved_views.locate(id)?;
        self.saved_views_mut().0.remove(index);
        Ok(())
    }

    /// Возвращает выделение подключённых корней. Цели внутри корня проверяет вызывающий код по индексу.
    ///
    /// # Errors
    /// Возвращает ошибку, если вида нет.
    pub fn restore_view(&mut self, id: SavedViewId) -> Result<ViewSelection, PersistenceError> {
        let (_, view) = self.view.saved_views.locate(id)?;
        let snapshot = Arc::clone(&view.snapshot);
        Ok(snapshot.restore(self))
    }
}
