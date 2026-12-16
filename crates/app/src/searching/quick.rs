#[path = "quick_catalog.rs"]
mod catalog;
#[path = "quick_popup.rs"]
mod popup;

use std::sync::{Arc, Weak};

use codeview_graph::NodeId;
use codeview_search::{PathId, SearchIndex};
use gpui_kit::{
    AppContext, Context, Focusable, ScrollStrategy, Task, UniformListScrollHandle, Window,
};

use self::catalog::{Catalog, Target};
use crate::app::shell::CodeView;

#[derive(Default)]
pub(in crate::app) struct QuickOpen {
    open: bool,
    recent: Vec<Target>,
    index: Weak<SearchIndex>,
    catalog: Option<Arc<Catalog>>,
    preparing: Option<Task<()>>,
    matching: Option<Task<()>>,
    matches: Option<Vec<usize>>,
    selected: usize,
    scroll: UniformListScrollHandle,
}

impl QuickOpen {
    fn use_index(&mut self, index: &Arc<SearchIndex>) {
        let next = Arc::downgrade(index);
        if !self.index.ptr_eq(&next) {
            self.index = next;
            self.preparing = None;
            self.catalog = None;
        }
    }

    pub(crate) const fn is_open(&self) -> bool {
        self.open
    }

    pub(crate) fn clear_recent(&mut self) {
        self.recent.clear();
    }

    fn remember(&mut self, target: Target) {
        self.recent.retain(|other| other != &target);
        self.recent.insert(0, target);
        self.recent.truncate(20);
    }

    fn len(&self) -> usize {
        self.matches.as_ref().map_or(self.recent.len(), Vec::len)
    }

    fn target(&self, ix: usize) -> Option<&Target> {
        match &self.matches {
            Some(rows) => self.catalog.as_ref()?.target(*rows.get(ix)?),
            None => self.recent.get(ix),
        }
    }
}

impl CodeView {
    pub(crate) fn open_paths(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.quick.open {
            return;
        }
        self.quick.open = true;
        self.search.read(cx).focus_handle(cx).focus(window, cx);
        self.refresh_quick(cx);
    }

    pub(crate) fn close_quick(&mut self, cx: &mut Context<'_, Self>) {
        if self.quick.open {
            self.quick.open = false;
            self.quick.preparing = None;
            self.quick.matching = None;
            self.quick.matches = None;
            cx.notify();
        }
    }

    pub(crate) fn refresh_quick(&mut self, cx: &mut Context<'_, Self>) {
        let Some(index) = self.search_index.as_ref() else {
            cx.notify();
            return;
        };
        let quick = &mut self.quick;
        quick.use_index(index);
        if !quick.open {
            return;
        }
        quick.matching = None;
        quick.selected = 0;
        quick.scroll.scroll_to_item(0, ScrollStrategy::Top);
        let query = self.search.read(cx).value().trim().to_owned();
        quick.matches = (!query.is_empty()).then(Vec::new);
        cx.notify();
        if quick.preparing.is_some() {
            return;
        }
        if let Some(catalog) = quick.catalog.clone() {
            if query.is_empty() {
                return;
            }
            quick.matching = Some(cx.spawn(async move |view, cx| {
                let active = Arc::new(());
                let request = Arc::downgrade(&active);
                let rows = cx
                    .background_spawn(async move { catalog.matches(&query, &request) })
                    .await;
                if let Err(error) = view.update(cx, |view, cx| {
                    if let Some(rows) = rows {
                        view.quick.matches = Some(rows);
                    }
                    view.quick.matching = None;
                    cx.notify();
                }) {
                    tracing::debug!(%error, "Окно закрыто до завершения поиска");
                }
            }));
        } else if let Some(snapshot) = self.snapshot.clone() {
            let index = Arc::clone(index);
            // Смена текста не прерывает подготовку того же снимка. После неё читаем последний запрос.
            quick.preparing = Some(cx.spawn(async move |view, cx| {
                let active = Arc::new(());
                let request = Arc::downgrade(&active);
                let catalog = cx
                    .background_spawn(async move { Catalog::prepare(&index, &snapshot, &request) })
                    .await;
                if let Err(error) = view.update(cx, |view, cx| {
                    view.quick.preparing = None;
                    if let Some(catalog) = catalog {
                        view.quick.catalog = Some(Arc::new(catalog));
                        view.refresh_quick(cx);
                    }
                }) {
                    tracing::debug!(%error, "Окно закрыто до подготовки списка");
                }
            }));
        }
    }

    pub(crate) fn move_quick(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        let quick = &mut self.quick;
        if quick.len() > 0 {
            quick.selected = quick
                .selected
                .saturating_add_signed(delta)
                .min(quick.len().saturating_sub(1));
            quick
                .scroll
                .scroll_to_item(quick.selected, ScrollStrategy::Nearest);
            cx.notify();
        }
        cx.stop_propagation();
    }

    pub(crate) fn dismiss_quick(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.close_quick(cx);
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.focus_handle.focus(window, cx);
    }

    pub(crate) fn accept_quick(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.quick.open {
            return;
        }
        let Some(target) = self.quick.target(self.quick.selected).cloned() else {
            return;
        };
        self.dismiss_quick(window, cx);
        match &target {
            Target::Path(path) => self.navigate_path(path, cx),
            Target::Symbol { location, .. } => {
                self.navigate_location(location, cx);
                self.quick.remember(target);
            }
        }
    }

    pub(crate) fn navigate_path(&mut self, path: &PathId, cx: &mut Context<'_, Self>) {
        if self
            .search_index
            .as_ref()
            .is_some_and(|index| index.tree_only(path))
        {
            self.set_mode(codeview_canvas::CanvasMode::TreeMap, cx);
        }
        let node = match path {
            PathId::File(file) => NodeId::File(file.clone()),
            PathId::Folder(folder) => NodeId::Folder(codeview_graph::FolderId::new(
                folder.root(),
                folder.path().clone(),
            )),
            _ => {
                tracing::warn!("Неизвестный вид пути в результатах поиска");
                return;
            }
        };
        self.quick.remember(Target::Path(path.clone()));
        self.navigate_node(&node, cx);
    }
}
