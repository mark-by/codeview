use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use codeview_canvas::{CanvasView, CodeSide, SourceExcerpt};
use codeview_lsp::QueryKind;
use codeview_model::{
    DocumentRevision, ExternalLocation, FileId, Location, QueryId, RelativePath, RootRevision,
    SourceLocation,
};
use codeview_persistence::WorkspaceRoot;
use codeview_source::SourceFile;
use codeview_symbols::{SelectedSymbol, SymbolAnswer};
use gpui_kit::{App, SharedString};

use super::super::{CodeView, Group};
use crate::app::symbol_selection::AnswerOrigin;
use crate::app::symbol_targets::code_side;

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
        side: CodeSide,
    },
    Stale,
}

pub(super) struct Row {
    pub(super) id: SharedString,
    pub(super) kind: &'static str,
    pub(super) path: SharedString,
    pub(super) query: QueryId,
    pub(super) location: SourceLocation,
    target: Option<usize>,
    side: CodeSide,
    external_source: Option<Arc<str>>,
}

impl Row {
    pub(super) fn snippet<'a>(&self, canvas: &'a CanvasView) -> Option<(&'a SourceExcerpt, usize)> {
        let location = self.location.workspace().ok()?;
        let (source, target) = source_target(canvas, (location, self.side))?;
        if self.target != Some(target) {
            return None;
        }
        if let Some(expected) = &self.external_source {
            let shown = source.document()?;
            if !same_document(expected, shown) {
                return None;
            }
        }
        Some((source, target))
    }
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
                side: code_side(self.symbol.id()),
            }
        } else {
            Status::Stale
        };
        if self.status.as_ref() == Some(&status) {
            return false;
        }
        let rows_changed = match (&self.status, &status) {
            (
                Some(Status::Current {
                    queries: old,
                    side: old_side,
                    ..
                }),
                Status::Current { queries, side, .. },
            ) => old != queries || old_side != side,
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
            && row.side == code_side(self.symbol.id())
            && row.snippet(view.canvas.read(cx)).is_some()
            && has_source_range(view, (&row.location, row.side))
            && view.answer_groups(&self.symbol).any(|group| {
                matches!(group, Group::Answer(answer)
                    if answer.query_id() == row.query && view.current_answer(answer))
            })
    }
}

fn collect_rows(view: &CodeView, answers: &[&SymbolAnswer], cx: &App) -> Vec<Row> {
    let mut seen = HashSet::new();
    let mut verified_sources = HashMap::new();
    let canvas = view.canvas.read(cx);
    let snapshot = view.snapshot.as_deref();
    let roots = snapshot.map_or(&[][..], codeview_workspace::RevisionSnapshot::roots);
    answers
        .iter()
        .flat_map(|answer| {
            let id = answer.symbol().id();
            let side = code_side(id);
            let resolve_external = side == CodeSide::Current
                && view
                    .symbols
                    .scope(id)
                    .is_some_and(|scope| matches!(scope.origin(), AnswerOrigin::Working(_)));
            answer.locations().iter().map(move |location| {
                (
                    answer.query_id(),
                    answer.kind(),
                    location.location(),
                    (side, resolve_external),
                )
            })
        })
        .filter_map(|(query, kind, location, (side, resolve_external))| {
            let promoted = if resolve_external {
                location.workspace().err().and_then(|external| {
                    resolve_location(external, roots, |file| {
                        *verified_sources.entry(file.clone()).or_insert_with(|| {
                            let shown = source_on(canvas, (file, side))?.document()?;
                            let source = snapshot?.source().get_file(file)?;
                            Some((shown, verified_revision(source, shown)?))
                        })
                    })
                })
            } else {
                None
            };
            let (location, external_source) = promoted.map_or_else(
                || (location.clone(), None),
                |(location, source)| (SourceLocation::Workspace(location), Some(source)),
            );
            if !seen.insert((query, location.clone())) {
                return None;
            }
            let target = location
                .workspace()
                .ok()
                .filter(|_| has_source_range(view, (&location, side)))
                .and_then(|location| source_target(canvas, (location, side)))
                .map(|(_, row)| row);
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
            Some(Row {
                id: id.into(),
                kind: kind_label(kind),
                path: path.into(),
                query,
                location,
                target,
                side,
                external_source,
            })
        })
        .collect()
}

fn resolve_location<'a>(
    external: &ExternalLocation,
    roots: &[WorkspaceRoot],
    displayed: impl FnOnce(&FileId) -> Option<(&'a Arc<str>, DocumentRevision)>,
) -> Option<(Location, Arc<str>)> {
    // Сессия LSP считает внешними даже файлы другого открытого корня.
    let path = external.url().to_file_path().ok()?;
    let (root, relative) = roots
        .iter()
        .filter_map(|root| path.strip_prefix(root.path()).ok().map(|path| (root, path)))
        .max_by_key(|(root, _)| root.path().components().count())?;
    let relative = RelativePath::new(relative.to_str()?).ok()?;
    let file = FileId::new(root.id(), relative);
    let (source, revision) = displayed(&file)?;
    (revision == external.revision())
        .then(|| (Location::new(file, external.range()), Arc::clone(source)))
}

fn source_on<'a>(
    canvas: &'a CanvasView,
    (file, side): (&FileId, CodeSide),
) -> Option<&'a SourceExcerpt> {
    match side {
        CodeSide::Base => canvas.base_source_excerpt(file),
        CodeSide::Current => canvas.source_excerpt(file),
        _ => None,
    }
}

fn verified_revision(source: &SourceFile, shown: &Arc<str>) -> Option<DocumentRevision> {
    // Снимок уже содержит ревизию. Холст может ещё показывать предыдущий исходник.
    same_document(source.text().ok()?, shown).then_some(source.revision())
}

fn same_document(expected: &Arc<str>, shown: &Arc<str>) -> bool {
    Arc::ptr_eq(expected, shown) || expected == shown
}

fn source_target<'a>(
    canvas: &'a CanvasView,
    (at, side): (&Location, CodeSide),
) -> Option<(&'a SourceExcerpt, usize)> {
    let source = source_on(canvas, (at.file(), side))?;
    Some((source, source.reference_row(at.range())?))
}

fn has_source_range(view: &CodeView, (at, side): (&SourceLocation, CodeSide)) -> bool {
    // Индекс проверяет границы UTF-8 по тому же снимку, что и исходник холста.
    side == CodeSide::Base
        || at.workspace().is_ok_and(|at| {
            view.search_index
                .as_ref()
                .is_some_and(|index| index.line_number(at).is_some())
        })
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
    use codeview_model::{ByteOffset, RootId, TextRange};
    use codeview_source::SourceSnapshot;

    use super::*;

    const FILE_PATH: &str = "src/lib.rs";
    const MAPPED: &str = "pub fn  old() {}\n";
    const DISPLAYED: &str = "pub fn  new() {}\n";

    fn external_location() -> anyhow::Result<ExternalLocation> {
        let range = TextRange::new(ByteOffset::new(8), ByteOffset::new(11))?;
        let uri = "file:///projects/beta/src/lib.rs".parse()?;
        let revision = DocumentRevision::from_content(MAPPED.as_bytes());
        Ok(ExternalLocation::new(uri, range, revision))
    }

    fn snapshot_with_file(root: RootId, text: &str) -> anyhow::Result<SourceSnapshot> {
        let files = [(RelativePath::new(FILE_PATH)?, text.as_bytes().to_vec())];
        Ok(SourceSnapshot::from_blobs(root, files.into()).0)
    }

    #[test]
    fn keeps_an_open_root_uri_external_without_displayed_source() -> anyhow::Result<()> {
        // В открытом корне нет показанного исходника для URI.
        let root = WorkspaceRoot::new(RootId::new(), "/projects/beta".into())?;
        let external = external_location()?;

        assert_eq!(resolve_location(&external, &[root], |_| None), None);
        Ok(())
    }

    #[test]
    fn resolves_a_file_uri_in_the_other_open_root() -> anyhow::Result<()> {
        // Arrange: в двух корнях есть один относительный путь.
        let first = WorkspaceRoot::new(RootId::new(), "/projects/alpha".into())?;
        let second = WorkspaceRoot::new(RootId::new(), "/projects/beta".into())?;
        let file = FileId::new(second.id(), RelativePath::new(FILE_PATH)?);
        let external = external_location()?;
        let snapshot = snapshot_with_file(second.id(), MAPPED)?;
        let shown = Arc::<str>::from(MAPPED);

        // Act: сопоставляем адрес сервера с открытыми корнями.
        let resolved = resolve_location(&external, &[first, second], |candidate| {
            let source = snapshot.get_file(candidate)?;
            Some((&shown, verified_revision(source, &shown)?))
        });

        // Assert: переход использует второй корень и сохраняет исходный диапазон.
        assert_eq!(
            resolved,
            Some((Location::new(file, external.range()), shown))
        );
        Ok(())
    }

    #[test]
    fn rejects_a_same_length_edit_in_the_other_open_root() -> anyhow::Result<()> {
        let first = WorkspaceRoot::new(RootId::new(), "/projects/alpha".into())?;
        let second = WorkspaceRoot::new(RootId::new(), "/projects/beta".into())?;
        let external = external_location()?;
        let shown = Arc::<str>::from(DISPLAYED);
        assert_eq!(MAPPED.len(), shown.len());
        assert_eq!(shown.get(8..11), Some("new"));
        let snapshot = snapshot_with_file(second.id(), DISPLAYED)?;

        let resolved = resolve_location(&external, &[first, second], |file| {
            let source = snapshot.get_file(file)?;
            Some((&shown, verified_revision(source, &shown)?))
        });

        assert_eq!(resolved, None);
        Ok(())
    }

    #[test]
    fn rejects_a_matching_snapshot_revision_when_the_canvas_shows_other_bytes() -> anyhow::Result<()>
    {
        let root = WorkspaceRoot::new(RootId::new(), "/projects/beta".into())?;
        let external = external_location()?;
        let snapshot = snapshot_with_file(root.id(), MAPPED)?;
        let shown = Arc::<str>::from(DISPLAYED);

        let resolved = resolve_location(&external, &[root], |file| {
            let source = snapshot.get_file(file)?;
            Some((&shown, verified_revision(source, &shown)?))
        });

        assert_eq!(resolved, None);
        Ok(())
    }
}
