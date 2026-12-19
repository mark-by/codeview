pub(super) mod code;
pub(super) mod quick;

use codeview_graph::NodeId;
use codeview_model::{FileId, RelativePath, RootId};
use codeview_search::{CodeMatch, SearchIndex, SearchOutcome};
use codeview_workspace::RevisionSnapshot;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::{Scrollable, ScrollableElement as _};
use gpui_kit::component::{ActiveTheme, Sizable as _, v_flex};
use gpui_kit::{App, Context, Div, ParentElement, SharedString, Styled, div};

use super::shell::CodeView;

pub(super) fn prepare_index(snapshot: &RevisionSnapshot) -> SearchIndex {
    let roots = snapshot.roots().iter().map(|root| (root.id(), root.path()));
    SearchIndex::from_roots(snapshot.source(), roots)
        .with_shared_inventory(std::sync::Arc::clone(snapshot.inventory()))
}

fn result_key<'a>(
    index: &SearchIndex,
    root: RootId,
    path: &'a RelativePath,
) -> std::borrow::Cow<'a, str> {
    let path = path.as_str();
    if index.has_multiple_roots() {
        format!("{}:{path}", root.as_uuid()).into()
    } else {
        path.into()
    }
}

#[derive(Clone, Copy)]
struct MatchResults<'a> {
    matches: &'a [CodeMatch],
    query_empty: bool,
    empty: &'static str,
}

impl CodeView {
    pub(super) fn refresh_search(&mut self, cx: &mut Context<'_, Self>) {
        self.refresh_quick(cx);
        self.refresh_code(cx);
        self.refresh_file(cx);
    }

    pub(crate) fn refresh_file(&mut self, cx: &mut Context<'_, Self>) {
        self.searched_file = self.selected_file(cx);
        self.search_message = None;
        let Some(index) = self.search_index.clone() else {
            self.file_results.clear();
            cx.notify();
            return;
        };
        let file_query = self.file_query.read(cx).value().to_string();
        if let Some(file) = &self.searched_file {
            match index.find_in_file(&file_query, file) {
                Ok(outcome) => {
                    let (matches, _) = results(outcome);
                    self.file_results = matches;
                }
                Err(error) => {
                    self.file_results.clear();
                    self.search_message = Some(error.to_string().into());
                }
            }
        } else {
            self.file_results.clear();
        }
        cx.notify();
    }

    pub(super) fn selected_file(&self, cx: &App) -> Option<FileId> {
        self.canvas
            .read(cx)
            .state()
            .selection()
            .selected_files()
            .find(|id| self.documents.contains_key(*id))
            .cloned()
    }

    pub(super) fn navigate_match(&mut self, found: &CodeMatch, cx: &mut Context<'_, Self>) {
        if self
            .search_index
            .as_ref()
            .and_then(|index| index.line_number(found.location()))
            .is_some()
        {
            self.navigate_location(found.location(), cx);
        }
    }

    pub(super) fn navigate_location(
        &mut self,
        location: &codeview_model::Location,
        cx: &mut Context<'_, Self>,
    ) {
        self.navigate_code(|canvas, cx| canvas.reveal_location(location, cx), cx);
    }

    pub(super) fn navigate_code(
        &mut self,
        reveal: impl FnOnce(
            &mut codeview_canvas::CanvasView,
            &mut Context<'_, codeview_canvas::CanvasView>,
        ),
        cx: &mut Context<'_, Self>,
    ) {
        self.cancel_symbol_navigation();
        if self.canvas.read(cx).mode() == codeview_canvas::CanvasMode::TreeMap {
            self.set_mode(codeview_canvas::CanvasMode::Graph, cx);
        }
        self.canvas.update(cx, reveal);
        self.view_state_changed(cx);
        cx.notify();
    }

    pub(super) fn navigate_node(&mut self, node: &NodeId, cx: &mut Context<'_, Self>) {
        self.cancel_symbol_navigation();
        self.canvas.update(cx, |canvas, cx| {
            expand_ancestors(canvas, node);
            canvas.reveal(node, cx);
        });
        self.view_state_changed(cx);
        cx.notify();
    }

    pub(super) fn render_file_results(&self, cx: &Context<'_, Self>) -> Scrollable<Div> {
        if self.selected_file(cx).is_none() {
            return result_list().child(empty_message("Select a code file on the canvas", cx));
        }
        self.render_matches(
            MatchResults {
                matches: &self.file_results,
                query_empty: self.file_query.read(cx).value().is_empty(),
                empty: "No matches in the selected file",
            },
            cx,
        )
    }

    fn render_matches(&self, input: MatchResults<'_>, cx: &Context<'_, Self>) -> Scrollable<Div> {
        let mut list = result_list();
        if input.matches.is_empty() && !input.query_empty {
            list = list.child(empty_message(input.empty, cx));
        }
        if let Some(index) = &self.search_index {
            for found in input.matches {
                list = list.child(match_button(found, index, cx));
            }
        }
        list
    }
}

fn results<T>(outcome: SearchOutcome<T>) -> (Vec<T>, Option<SharedString>) {
    match outcome {
        SearchOutcome::EmptyQuery => (Vec::new(), None),
        SearchOutcome::NoMatches => (Vec::new(), Some("No matches".into())),
        SearchOutcome::Matches(matches) => (matches, None),
        _ => {
            tracing::warn!("unknown search outcome variant");
            (Vec::new(), Some("Search result is unavailable".into()))
        }
    }
}

fn expand_ancestors(canvas: &mut codeview_canvas::CanvasView, node: &NodeId) {
    let root = node.root();
    let mut prefix = node.path().as_str();
    while let Some((parent, _)) = prefix.rsplit_once('/') {
        if let Ok(path) = codeview_model::RelativePath::new(parent) {
            canvas
                .state_mut()
                .expansion_mut()
                .expand(codeview_graph::FolderId::new(root, path));
        }
        prefix = parent;
    }
}

fn result_list() -> Scrollable<Div> {
    v_flex().gap_1().max_h_64().overflow_y_scrollbar()
}

fn empty_message(message: &'static str, cx: &App) -> Div {
    div()
        .p_2()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(message)
}

fn match_button(found: &CodeMatch, index: &SearchIndex, cx: &Context<'_, CodeView>) -> Button {
    let location = found.location();
    let file = location.file();
    let label = format!("{}:{}", index.display_path(file), found.line().get());
    Button::new(SharedString::from(format!(
        "search-file:{}:{}",
        result_key(index, file.root(), file.path()),
        location.range().start().get()
    )))
    .ghost()
    .xsmall()
    .label(label)
    .on_click({
        let found = found.clone();
        cx.listener(move |view, _, _, cx| view.navigate_match(&found, cx))
    })
}
