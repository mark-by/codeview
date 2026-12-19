use std::collections::{BTreeMap, BTreeSet};

use codeview_model::RelativePath;
use serde::{Deserialize, Serialize};

/// Видимость путей и состояние папок в дереве файлов левой панели.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "StoredFileTree")]
pub struct FileTreeState {
    hidden: BTreeSet<RelativePath>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    shown: BTreeSet<RelativePath>,
    expanded: BTreeSet<RelativePath>,
    root_hidden: bool,
    root_collapsed: bool,
}

#[derive(Deserialize)]
struct StoredFileTree {
    hidden: BTreeSet<RelativePath>,
    #[serde(default)]
    shown: BTreeSet<RelativePath>,
    #[serde(default)]
    expanded: BTreeSet<RelativePath>,
    // Проверяем старые пути. По списку закрытых папок нельзя восстановить явные раскрытия.
    #[serde(default, rename = "collapsed")]
    _collapsed: BTreeSet<RelativePath>,
    root_hidden: bool,
    root_collapsed: bool,
}

impl TryFrom<StoredFileTree> for FileTreeState {
    type Error = &'static str;

    fn try_from(tree: StoredFileTree) -> Result<Self, Self::Error> {
        if !tree.hidden.is_disjoint(&tree.shown) {
            return Err("Для одного пути заданы показ и скрытие");
        }
        Ok(Self {
            hidden: tree.hidden,
            shown: tree.shown,
            expanded: tree.expanded,
            root_hidden: tree.root_hidden,
            root_collapsed: tree.root_collapsed,
        })
    }
}

impl FileTreeState {
    /// Создаёт состояние дерева. Флаги `root` указывают, скрыт ли корень и свёрнут ли он.
    pub const fn new(
        hidden: BTreeSet<RelativePath>,
        expanded: BTreeSet<RelativePath>,
        root: (bool, bool),
    ) -> Self {
        let (root_hidden, root_collapsed) = root;
        Self {
            hidden,
            shown: BTreeSet::new(),
            expanded,
            root_hidden,
            root_collapsed,
        }
    }

    /// Возвращает пути с явным правилом скрытия.
    pub const fn hidden(&self) -> &BTreeSet<RelativePath> {
        &self.hidden
    }

    /// Возвращает пути с явным правилом показа.
    pub const fn shown(&self) -> &BTreeSet<RelativePath> {
        &self.shown
    }

    /// Заменяет правила всей ветки, включая временно отсутствующие пути.
    pub fn set_visible(&mut self, path: Option<RelativePath>, show: bool) {
        let Some(path) = path else {
            self.root_hidden = !show;
            self.hidden.clear();
            self.shown.clear();
            return;
        };
        let outside =
            |entry: &RelativePath| !std::path::Path::new(entry.as_str()).starts_with(path.as_str());
        self.hidden.retain(outside);
        self.shown.retain(outside);
        let rules = if show {
            &mut self.shown
        } else {
            &mut self.hidden
        };
        rules.insert(path);
    }

    /// Меняет раскрытие папок независимо от правил видимости.
    #[must_use]
    pub fn with_disclosure(&self, expanded: BTreeSet<RelativePath>, root_collapsed: bool) -> Self {
        Self {
            hidden: self.hidden.clone(),
            shown: self.shown.clone(),
            expanded,
            root_hidden: self.root_hidden,
            root_collapsed,
        }
    }

    /// Возвращает папки, которые пользователь раскрыл в дереве.
    pub const fn expanded(&self) -> &BTreeSet<RelativePath> {
        &self.expanded
    }

    /// Показывает, скрыт ли корень проекта.
    pub const fn root_hidden(&self) -> bool {
        self.root_hidden
    }

    /// Показывает, свёрнут ли корень проекта.
    pub const fn root_collapsed(&self) -> bool {
        self.root_collapsed
    }
}

/// Сохраняемый набор раскрытых папок.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpansionState {
    expanded: BTreeSet<RelativePath>,
}

impl ExpansionState {
    pub(crate) const EMPTY: Self = Self {
        expanded: BTreeSet::new(),
    };

    /// Сохранённые пути раскрытых папок, независимо от готовности metadata scan.
    pub fn paths(&self) -> impl Iterator<Item = &RelativePath> {
        self.expanded.iter()
    }

    /// Отмечает папку раскрытой.
    pub fn expand(&mut self, path: RelativePath) {
        self.expanded.insert(path);
    }

    /// Отмечает папку свёрнутой.
    pub fn collapse(&mut self, path: &RelativePath) {
        self.expanded.remove(path);
    }

    /// Проверяет сохранённое состояние папки.
    pub fn is_expanded(&self, path: &RelativePath) -> bool {
        self.expanded.contains(path)
    }
}

/// Панели, видимость которых принадлежит durable workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Panel {
    /// Локальные файлы.
    LocalFiles,
    /// Настройки tree map.
    TreeMap,
    /// Настройки layout.
    Layout,
    /// Настройки связей.
    Edges,
    /// Выбранные символы.
    SelectedSymbols,
    /// Языковые серверы.
    LanguageServers,
}

/// Видимость известных панелей без сохранения их transient-содержимого.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelStates {
    visible: BTreeMap<Panel, bool>,
}

impl PanelStates {
    /// Изменяет видимость панели.
    pub fn set_visible(&mut self, panel: Panel, visible: bool) {
        self.visible.insert(panel, visible);
    }

    /// Возвращает видимость панели; незаданная панель скрыта.
    pub fn is_visible(&self, panel: Panel) -> bool {
        self.visible.get(&panel).copied().unwrap_or(false)
    }
}

/// Именованные активные фильтры одного класса.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterSet {
    active: BTreeSet<String>,
}

impl FilterSet {
    /// Активирует стабильный идентификатор фильтра.
    pub fn activate(&mut self, filter: &str) {
        self.active.insert(filter.to_owned());
    }

    /// Деактивирует фильтр.
    pub fn deactivate(&mut self, filter: &str) {
        self.active.remove(filter);
    }

    /// Проверяет активность фильтра.
    pub fn is_active(&self, filter: &str) -> bool {
        self.active.contains(filter)
    }
}

/// Режимы Unified и Split всегда показывают подсветку изменений.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DiffStyle {
    /// Рабочая версия без подсветки изменений.
    Plain,
    /// Рабочая версия с подсветкой изменений.
    #[default]
    Changes,
    /// Обе версии в одной колонке.
    Unified,
    /// Версии в соседних колонках.
    Split,
}

/// Параметры сравнения без временных раскрытий отдельных блоков.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ComparisonSettings {
    /// Показывать сравнение.
    pub visible: bool,
    /// Скрывать неизменённые файлы независимо от видимости сравнения.
    pub only_changed: bool,
    /// Расположение версий и подсветка изменений.
    pub style: DiffStyle,
    /// Сворачивать строки за пределами контекста.
    pub collapse: bool,
    /// Число соседних строк или штатное значение холста.
    pub context: Option<usize>,
}

/// Раздельные display-only и layout-affecting фильтры.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceFilters {
    display: FilterSet,
    layout: FilterSet,
    /// Параметры сравнения в основной папке.
    #[serde(default)]
    pub comparison: ComparisonSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ordinary_edge_limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    connection_depth: Option<std::num::NonZeroUsize>,
}

impl WorkspaceFilters {
    /// Глубина обхода, если пользователь изменил значение по умолчанию.
    pub const fn connection_depth(&self) -> Option<std::num::NonZeroUsize> {
        self.connection_depth
    }

    /// Отсутствие значения сохраняет совместимость с прежними рабочими областями.
    pub const fn set_connection_depth(&mut self, depth: Option<std::num::NonZeroUsize>) {
        self.connection_depth = depth;
    }

    /// Возвращает сохранённый лимит, если workspace его явно задал.
    pub const fn ordinary_edge_limit(&self) -> Option<usize> {
        self.ordinary_edge_limit
    }

    /// Сохраняет переопределение лимита обычных связей.
    pub const fn set_ordinary_edge_limit(&mut self, limit: Option<usize>) {
        self.ordinary_edge_limit = limit;
    }

    /// Возвращает display-only фильтры.
    pub const fn display(&self) -> &FilterSet {
        &self.display
    }

    /// Возвращает display-only фильтры для изменения.
    pub const fn display_mut(&mut self) -> &mut FilterSet {
        &mut self.display
    }

    /// Возвращает фильтры, влияющие на layout.
    pub const fn layout(&self) -> &FilterSet {
        &self.layout
    }

    /// Возвращает фильтры, влияющие на layout, для изменения.
    pub const fn layout_mut(&mut self) -> &mut FilterSet {
        &mut self.layout
    }
}
