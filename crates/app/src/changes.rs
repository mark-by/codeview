use std::{collections::BTreeSet, sync::Arc};

use codeview_canvas::{DiffMode, SourceExcerpt};
use codeview_model::{ByteOffset, FileId, Location, RootId, TextRange};
use codeview_search::PathId;
use gpui_kit::Context;

use crate::{CodeView, git_lines::WorkingChanges, shell::NavigationSection};

mod panel;

enum ChangePanelRow {
    Root(RootId),
    File(FileId),
}

#[derive(Default)]
pub(crate) struct Changes {
    pub(crate) data: Arc<WorkingChanges>,
    pub(crate) changed_files: Arc<BTreeSet<FileId>>,
    pub(crate) only_changed: bool,
    pub(crate) blocks: Vec<(FileId, usize)>,
    panel_rows: Vec<ChangePanelRow>,
    active: usize,
}

impl Changes {
    pub(crate) fn new(data: WorkingChanges) -> Self {
        let roots: BTreeSet<_> = data
            .repositories
            .keys()
            .chain(data.errors.keys())
            .copied()
            .collect();
        let mut files = data.files.keys().peekable();
        let mut panel_rows = Vec::with_capacity(roots.len() + data.files.len());
        for root in roots {
            panel_rows.push(ChangePanelRow::Root(root));
            while let Some(file) = files.next_if(|file| file.root() == root) {
                panel_rows.push(ChangePanelRow::File(file.clone()));
            }
        }
        let changed_files = Arc::new(data.files.keys().cloned().collect());
        let blocks = data
            .files
            .iter()
            .flat_map(|(file, change)| {
                (0..change.hunks.len()).map(move |index| (file.clone(), index))
            })
            .collect();
        Self {
            data: Arc::new(data),
            changed_files,
            panel_rows,
            blocks,
            ..Self::default()
        }
    }

    pub(crate) fn has_git(&self) -> bool {
        !self.data.repositories.is_empty() || !self.data.errors.is_empty()
    }

    pub(crate) fn replace(&mut self, mut next: Self) {
        next.only_changed = self.only_changed && next.has_git();
        if let Some(key) = self.blocks.get(self.active)
            && let Ok(index) = next.blocks.binary_search(key)
        {
            next.active = index;
        }
        *self = next;
    }
}

pub(crate) enum ChangeAction {
    Mode(DiffMode),
    Highlight(bool),
    Collapse(bool),
    Context(usize),
    Diff(bool),
    OnlyChanged(bool),
    Next,
    Previous,
    File(FileId),
}

impl CodeView {
    pub(crate) fn cycle_diff(&mut self, reverse: bool, cx: &mut Context<'_, Self>) {
        let current = self.canvas.read(cx).diff_options().mode;
        let mode = match (current, reverse) {
            (DiffMode::Changes, false) | (DiffMode::Split, true) => DiffMode::Unified,
            (DiffMode::Unified, false) | (DiffMode::Changes, true) => DiffMode::Split,
            (DiffMode::Split, false) | (DiffMode::Unified, true) => DiffMode::Changes,
        };
        self.change_action(ChangeAction::Mode(mode), cx);
    }

    pub(crate) fn change_action(&mut self, action: ChangeAction, cx: &mut Context<'_, Self>) {
        let changes = &mut self.changes;
        match action {
            ChangeAction::Mode(mode) => self.canvas.update(cx, |canvas, cx| {
                let mut options = canvas.diff_options().clone();
                options.mode = mode;
                if mode != DiffMode::Changes {
                    options.highlight = true;
                }
                canvas.set_diff_options(options, cx);
            }),
            ChangeAction::Highlight(enabled) => self.canvas.update(cx, |canvas, cx| {
                let mut options = canvas.diff_options().clone();
                options.highlight = enabled;
                if !enabled {
                    options.mode = DiffMode::Changes;
                }
                canvas.set_diff_options(options, cx);
            }),
            ChangeAction::Collapse(enabled) => self.canvas.update(cx, |canvas, cx| {
                let mut options = canvas.diff_options().clone();
                options.collapse = enabled;
                options.expanded.clear();
                canvas.set_diff_options(options, cx);
            }),
            ChangeAction::Context(count) => self.canvas.update(cx, |canvas, cx| {
                let mut options = canvas.diff_options().clone();
                options.context = count;
                options.expanded.clear();
                canvas.set_diff_options(options, cx);
            }),
            ChangeAction::Diff(enabled) => {
                self.canvas.update(cx, |canvas, cx| {
                    canvas.set_diff_visible(enabled, cx);
                });
            }
            ChangeAction::OnlyChanged(enabled) => {
                if changes.only_changed == enabled {
                    return;
                }
                changes.only_changed = enabled;
                self.apply_root_display(cx);
            }
            ChangeAction::File(file) => {
                let first = changes.blocks.partition_point(|(id, _)| id < &file);
                if changes.blocks.get(first).is_some_and(|(id, _)| id == &file) {
                    changes.active = first;
                    self.reveal_change(cx);
                } else if self.documents.contains_key(&file) {
                    self.navigate_path(&PathId::File(file), cx);
                }
            }
            ChangeAction::Next | ChangeAction::Previous => {
                let count = changes.blocks.len();
                if count == 0 {
                    return;
                }
                changes.active = match action {
                    ChangeAction::Next => (changes.active + 1) % count,
                    _ => changes.active.checked_sub(1).unwrap_or(count - 1),
                };
                self.reveal_change(cx);
            }
        }
        cx.notify();
    }

    fn reveal_change(&mut self, cx: &mut Context<'_, Self>) {
        let Some((file, index)) = self.changes.blocks.get(self.changes.active) else {
            return;
        };
        let Some(change) = self.changes.data.files.get(file) else {
            return;
        };
        let Some(hunk) = change.hunks.get(*index) else {
            return;
        };
        if hunk.new.is_empty()
            && self.canvas.update(cx, |canvas, cx| {
                canvas.reveal_deletion((file, hunk.old.start), cx)
            })
        {
            return;
        }
        let Some(source) = self.canvas.read(cx).source_excerpt(file) else {
            self.set_navigation(NavigationSection::Changes, cx);
            return;
        };
        if let Some(location) = row_location((file, source), hunk.new.start) {
            self.navigate_location(&location, cx);
        } else {
            self.navigate_path(&PathId::File(file.clone()), cx);
        }
    }
}

fn row_location((file, source): (&FileId, &SourceExcerpt), row: usize) -> Option<Location> {
    let last = source.lines().len().checked_sub(1)?;
    let offset = source.line_offset(row.min(last))?;
    let offset = ByteOffset::new(u32::try_from(offset).ok()?);
    let range = TextRange::new(offset, offset).ok()?;
    Some(Location::new(file.clone(), range))
}
