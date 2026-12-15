use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use codeview_model::FileId;
use codeview_search::{CodeMatch, CodeResults, SearchIndex};
use gpui_kit::{ScrollStrategy, SharedString, Task, UniformListScrollHandle};

#[path = "code_rows.rs"]
mod rows;
#[path = "code_runtime.rs"]
mod runtime;
#[path = "code_ui.rs"]
mod ui;

#[derive(Default)]
pub(crate) struct CodeSearch {
    case_sensitive: bool,
    regex: bool,
    status: SearchStatus,
    results: Option<CodeResults>,
    source: Option<Arc<SearchIndex>>,
    rows: Vec<SearchRow>,
    collapsed: BTreeSet<FileId>,
    selected: Option<usize>,
    generation: u64,
    cancelled: Option<Arc<AtomicBool>>,
    receiving: Option<Task<()>>,
    scroll: UniformListScrollHandle,
}

#[derive(Default)]
struct Progress {
    scanned: usize,
    total: usize,
    matches: usize,
}

#[derive(Default)]
enum SearchStatus {
    #[default]
    Idle,
    Running(Progress),
    Complete,
    Cancelled,
    Failed(SharedString),
}

enum SearchRow {
    Group(GroupRow),
    Match(usize),
}

struct GroupRow {
    file: FileId,
    matches: usize,
}

struct SourceIdentity<'source, 'current> {
    source: &'source Arc<SearchIndex>,
    current: Option<&'current Arc<SearchIndex>>,
}

impl CodeSearch {
    pub(crate) fn reset(&mut self) -> u64 {
        if let Some(cancelled) = self.cancelled.take() {
            cancelled.store(true, Ordering::Relaxed);
        }
        self.receiving = None;
        self.generation = self.generation.wrapping_add(1);
        self.results = None;
        self.source = None;
        self.rows.clear();
        self.selected = None;
        self.status = SearchStatus::Idle;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.generation
    }

    fn accepts(&self, request: u64, sources: SourceIdentity<'_, '_>) -> bool {
        self.generation == request
            && sources
                .current
                .is_some_and(|current| Arc::ptr_eq(current, sources.source))
    }

    fn finish(&mut self, results: Option<CodeResults>, source: Arc<SearchIndex>) {
        self.receiving = None;
        self.cancelled = None;
        match results {
            Some(results) => {
                self.results = Some(results);
                self.source = Some(source);
                self.status = SearchStatus::Complete;
                self.selected = self
                    .results
                    .as_ref()
                    .and_then(|results| (!results.hits().is_empty()).then_some(0));
                self.rebuild_rows();
            }
            None => {
                self.results = None;
                self.source = None;
                self.rows.clear();
                self.selected = None;
                self.status = SearchStatus::Cancelled;
            }
        }
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        let Some(results) = &self.results else {
            return;
        };
        for group in results.groups() {
            let range = group.range();
            self.rows.push(SearchRow::Group(GroupRow {
                file: group.file().clone(),
                matches: range.len(),
            }));
            if !self.collapsed.contains(group.file()) {
                self.rows.extend(range.map(SearchRow::Match));
            }
        }
    }

    fn select(&mut self, hit: usize) {
        if self
            .results
            .as_ref()
            .is_some_and(|results| hit < results.hits().len())
        {
            self.selected = Some(hit);
        }
    }

    fn move_selection(&mut self, delta: isize) -> Option<CodeMatch> {
        let len = self
            .results
            .as_ref()
            .map_or(0, |results| results.hits().len());
        if len == 0 {
            return None;
        }
        let selected = match self.selected {
            Some(selected) => selected.saturating_add_signed(delta).min(len - 1),
            None if delta < 0 => len - 1,
            None => 0,
        };
        self.selected = Some(selected);
        let found = self.results.as_ref()?.hits().get(selected).cloned()?;
        if self.collapsed.remove(found.location().file()) {
            self.rebuild_rows();
        }
        if let Some(row) = self
            .rows
            .iter()
            .position(|row| matches!(row, SearchRow::Match(hit) if *hit == selected))
        {
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        Some(found)
    }
}

impl Drop for CodeSearch {
    fn drop(&mut self) {
        if let Some(cancelled) = self.cancelled.take() {
            cancelled.store(true, Ordering::Relaxed);
        }
    }
}
