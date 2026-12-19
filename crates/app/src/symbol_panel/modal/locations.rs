use std::{collections::HashSet, rc::Rc};

use codeview_canvas::CanvasView;
use codeview_lsp::QueryKind;
use codeview_model::{FileId, Location, QueryId, RelativePath, RootRevision, SourceLocation};
use codeview_persistence::WorkspaceRoot;
use codeview_symbols::{SelectedSymbol, SymbolAnswer};
use gpui_kit::{App, SharedString};

use super::super::{CodeView, Group};
use crate::app::symbol_selection::AnswerOrigin;

pub(super) struct Locations {
    symbol: SelectedSymbol,
    revision: Option<RootRevision>,
    status: Option<Status>,
    rows: Rc<[Row]>,
    selected: Option<usize>,
}

#[derive(PartialEq, Eq)]
enum Status {
    Current {
        queries: Vec<QueryId>,
        pending: bool,
    },
    Stale,
}

pub(super) struct Row {
    pub(super) id: SharedString,
    pub(super) kind: &'static str,
    pub(super) path: SharedString,
    pub(super) query: QueryId,
    pub(super) location: SourceLocation,
    pub(super) target: Option<usize>,
    pub(super) base: bool,
}

impl Locations {
    pub(super) fn new(view: &CodeView, symbol: SelectedSymbol, cx: &App) -> Self {
        let revision = view
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.root_revision());
        let mut locations = Self {
            symbol,
            revision,
            status: None,
            rows: Rc::from([]),
            selected: None,
        };
        locations.refresh(view, cx);
        locations
    }

    fn is_current(&self, view: &CodeView) -> bool {
        let prepared = view.prepared_revision.map(|(source, _)| source);
        let latest = view
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.root_revision());
        self.revision.is_some()
            && self.revision == prepared
            && self.revision == latest
            && view.symbols.state().selection().get(self.symbol.id()) == Some(&self.symbol)
    }

    pub(super) fn refresh(&mut self, view: &CodeView, cx: &App) -> bool {
        let mut answers = Vec::new();
        let mut pending = false;
        let status = if self.is_current(view) {
            for group in view.answer_groups(&self.symbol) {
                match group {
                    Group::Loading(_) => pending = true,
                    Group::Answer(answer) if view.current_answer(answer) => answers.push(answer),
                    Group::Answer(_) => {}
                }
            }
            Status::Current {
                queries: answers.iter().map(|answer| answer.query_id()).collect(),
                pending,
            }
        } else {
            Status::Stale
        };
        if self.status.as_ref() == Some(&status) {
            return false;
        }
        let rows_changed = match (&self.status, &status) {
            (Some(Status::Current { queries: old, .. }), Status::Current { queries, .. }) => {
                old != queries
            }
            _ => true,
        };
        self.status = Some(status);
        if rows_changed {
            let rows = collect_rows(view, &answers, cx);
            let selected_id = self.selected.and_then(|index| self.rows.get(index));
            self.selected = selected_id
                .and_then(|row| rows.iter().position(|next| next.id == row.id))
                .or_else(|| rows.iter().position(|row| row.target.is_some()));
            self.rows = rows.into();
        }
        true
    }

    pub(super) fn rows(&self) -> Rc<[Row]> {
        Rc::clone(&self.rows)
    }

    pub(super) const fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub(super) const fn empty_message(&self) -> &'static str {
        match &self.status {
            Some(Status::Current { pending: true, .. }) => "Loading locations…",
            Some(Status::Current { pending: false, .. }) => "No locations returned",
            Some(Status::Stale) | None => "These locations are no longer current",
        }
    }

    pub(super) fn select_adjacent(&mut self, forward: bool) -> Option<usize> {
        let current = self.selected?;
        let next = if forward {
            (current.saturating_add(1)..self.rows.len())
                .find(|&index| self.rows.get(index).is_some_and(|row| row.target.is_some()))
        } else {
            (0..current)
                .rev()
                .find(|&index| self.rows.get(index).is_some_and(|row| row.target.is_some()))
        }?;
        self.selected = Some(next);
        Some(next)
    }

    pub(super) fn can_navigate(&self, row: &Row, (view, cx): (&CodeView, &App)) -> bool {
        self.is_current(view)
            && row.target.is_some()
            && row.target == target_row(view.canvas.read(cx), view, (&row.location, row.base))
            && view.answer_groups(&self.symbol).any(|group| {
                matches!(group, Group::Answer(answer)
                    if answer.query_id() == row.query && view.current_answer(answer))
            })
    }
}

fn collect_rows(view: &CodeView, answers: &[&SymbolAnswer], cx: &App) -> Vec<Row> {
    let mut seen = HashSet::new();
    let canvas = view.canvas.read(cx);
    let roots = view
        .snapshot
        .as_ref()
        .map_or(&[][..], |snapshot| snapshot.roots());
    answers
        .iter()
        .flat_map(|answer| {
            let id = answer.symbol().id();
            let base = view.symbols.is_base(id);
            let resolve_external = !base
                && view
                    .symbols
                    .scope(id)
                    .is_some_and(|scope| matches!(scope.origin(), AnswerOrigin::Working(_)));
            answer.locations().iter().map(move |location| {
                let location = if resolve_external {
                    resolve_location(location.location(), roots)
                } else {
                    location.location().clone()
                };
                (answer.query_id(), answer.kind(), location, base)
            })
        })
        .filter(|(query, _, location, _)| seen.insert((*query, location.clone())))
        .map(|(query, kind, location, base)| {
            let target = target_row(canvas, view, (&location, base));
            let (identity, path, range) = match location.workspace() {
                Ok(location) => {
                    let file = location.file();
                    let path = view.search_index.as_ref().map_or_else(
                        || file.path().as_str().into(),
                        |index| index.display_path(file),
                    );
                    let label = target.map_or_else(
                        || path.to_string(),
                        |index| format!("{path}:{}", index.saturating_add(1)),
                    );
                    let identity = format!("{}:{}", file.root().as_uuid(), file.path().as_str());
                    (identity, label, location.range())
                }
                Err(location) => {
                    let url = location.url().to_string();
                    (url.clone(), url, location.range())
                }
            };
            let id = format!(
                "symbol-detail:{}:{identity}:{}:{}",
                query.as_uuid(),
                range.start().get(),
                range.end().get()
            );
            Row {
                id: id.into(),
                kind: kind_label(kind),
                path: path.into(),
                query,
                location,
                target,
                base,
            }
        })
        .collect()
}

fn resolve_location(at: &SourceLocation, roots: &[WorkspaceRoot]) -> SourceLocation {
    let Some(location) = at.workspace().err().and_then(|external| {
        // Сессия LSP считает внешними даже файлы другого открытого корня.
        let path = external.url().to_file_path().ok()?;
        let (root, relative) = roots
            .iter()
            .filter_map(|root| path.strip_prefix(root.path()).ok().map(|path| (root, path)))
            .max_by_key(|(root, _)| root.path().components().count())?;
        let relative = RelativePath::new(relative.to_str()?).ok()?;
        Some(Location::new(
            FileId::new(root.id(), relative),
            external.range(),
        ))
    }) else {
        return at.clone();
    };
    SourceLocation::Workspace(location)
}

fn target_row(
    canvas: &CanvasView,
    view: &CodeView,
    (at, base): (&SourceLocation, bool),
) -> Option<usize> {
    let at = at.workspace().ok()?;
    if base {
        return canvas
            .base_source_excerpt(at.file())?
            .reference_row(at.range());
    }
    // Индекс проверяет границы UTF-8 по тому же снимку, что и исходник холста.
    view.search_index.as_ref()?.line_number(at)?;
    canvas.source_excerpt(at.file())?.reference_row(at.range())
}

const fn kind_label(kind: QueryKind) -> &'static str {
    match kind {
        QueryKind::Definition => "Definition",
        QueryKind::References => "Reference",
        QueryKind::Implementation => "Implementation",
        QueryKind::TypeDefinition => "Type definition",
        QueryKind::Callers => "Caller",
        QueryKind::Callees => "Callee",
        QueryKind::Ancestors => "Ancestor",
        QueryKind::Descendants => "Descendant",
        _ => "Location",
    }
}

#[cfg(test)]
mod tests {
    use codeview_model::{ByteOffset, ExternalLocation, RootId, TextRange};

    use super::*;

    #[test]
    fn resolves_a_file_uri_in_the_other_open_root() -> anyhow::Result<()> {
        // Arrange: в двух корнях есть один относительный путь.
        let first = WorkspaceRoot::new(RootId::new(), "/projects/alpha".into())?;
        let second = WorkspaceRoot::new(RootId::new(), "/projects/beta".into())?;
        let file = FileId::new(second.id(), RelativePath::new("src/lib.rs")?);
        let range = TextRange::new(ByteOffset::new(8), ByteOffset::new(11))?;
        let external = ExternalLocation::new("file:///projects/beta/src/lib.rs".parse()?, range);
        let answer = SourceLocation::External(external);

        // Act: сопоставляем адрес сервера с открытыми корнями.
        let shown = resolve_location(&answer, &[first, second]);

        // Assert: переход использует второй корень и сохраняет исходный диапазон.
        assert_eq!(shown, SourceLocation::Workspace(Location::new(file, range)));
        Ok(())
    }
}
