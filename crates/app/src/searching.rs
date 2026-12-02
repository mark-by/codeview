use std::collections::BTreeSet;

use codeview_canvas::CanvasDelta;
use codeview_graph::NodeId;
use codeview_model::FileId;
use codeview_search::{CodeMatch, PathId, SearchOutcome};
use gpui_kit::component::{
    ActiveTheme, Sizable as _,
    button::{Button, ButtonVariants as _},
    scroll::{Scrollable, ScrollableElement as _},
    v_flex,
};
use gpui_kit::*;

use super::shell::CodeView;

struct MatchResults<'a> {
    matches: &'a [CodeMatch],
    query_empty: bool,
    empty: &'static str,
    kind: &'static str,
}

impl CodeView {
    pub(super) fn refresh_search(&mut self, cx: &mut Context<'_, Self>) {
        let Some(index) = self.search_index.clone() else {
            self.path_results.clear();
            self.code_results.clear();
            self.file_results.clear();
            cx.notify();
            return;
        };
        let path_query = self.search.read(cx).value().to_string();
        let code_query = self.code_query.read(cx).value().to_string();
        let file_query = self.file_query.read(cx).value().to_string();
        let (paths, _) = results(index.find_paths(&path_query));
        let displayed = self.displayed_files(cx);
        let (code, _) = results(index.find_in_code(&code_query, &displayed));
        self.path_results = paths;
        self.code_results = code;
        self.search_message = None;
        if let Some(file) = self.selected_file(cx) {
            match index.find_in_file(&file_query, &file) {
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

    fn displayed_files(&self, cx: &App) -> BTreeSet<FileId> {
        self.canvas
            .read(cx)
            .snapshot()
            .into_iter()
            .flat_map(|snapshot| snapshot.nodes())
            .filter_map(|node| match node.id() {
                NodeId::File(file) => Some(file.clone()),
                NodeId::Folder(_) => None,
            })
            .collect()
    }

    pub(super) fn selected_file(&self, cx: &App) -> Option<FileId> {
        self.canvas
            .read(cx)
            .state()
            .selection()
            .selected_files()
            .next()
            .cloned()
    }

    pub(super) fn navigate_path(&mut self, path: &PathId, cx: &mut Context<'_, Self>) {
        let node = match path {
            PathId::File(file) => NodeId::File(file.clone()),
            PathId::Folder(folder) => NodeId::Folder(codeview_graph::FolderId::new(
                folder.root(),
                folder.path().clone(),
            )),
            _ => {
                tracing::warn!("unknown path search result variant");
                return;
            }
        };
        self.navigate_node(node, cx);
    }

    pub(super) fn navigate_match(&mut self, found: &CodeMatch, cx: &mut Context<'_, Self>) {
        self.navigate_node(NodeId::File(found.location().file().clone()), cx);
    }

    pub(super) fn navigate_node(&mut self, node: NodeId, cx: &mut Context<'_, Self>) {
        self.canvas.update(cx, |canvas, cx| {
            expand_ancestors(canvas, &node);
            canvas
                .state_mut()
                .selection_mut()
                .replace_node(node.clone());
            let dependencies = canvas.state().filters().display().dependencies_visible();
            canvas.set_dependencies_visible(dependencies, cx);
            canvas.state_mut().camera_mut().fit();
            canvas.set_dependencies_visible(dependencies, cx);
            let bounds = canvas.snapshot().and_then(|snapshot| {
                snapshot
                    .nodes()
                    .iter()
                    .find(|candidate| candidate.id() == &node)
                    .map(|node| node.bounds())
            });
            if let Some(bounds) =
                bounds.filter(|bounds| bounds.width() > 0.0 && bounds.height() > 0.0)
            {
                let origin = bounds.origin();
                canvas
                    .state_mut()
                    .camera_mut()
                    .pan_by(CanvasDelta::new(-origin.x(), -origin.y()));
                canvas.set_dependencies_visible(dependencies, cx);
            }
        });
        self.refresh_search(cx);
        self.view_state_changed(cx);
        cx.notify();
    }

    pub(super) fn render_path_results(&self, cx: &mut Context<'_, Self>) -> Scrollable<Div> {
        let mut list = result_list();
        if self.path_results.is_empty() && !self.search.read(cx).value().is_empty() {
            return list.child(empty_message("No matching files or folders", cx));
        }
        for path in &self.path_results {
            let path = path.clone();
            list = list.child(
                Button::new(SharedString::from(format!(
                    "search-path:{}",
                    path.path().as_str()
                )))
                .ghost()
                .xsmall()
                .label(path.path().as_str().to_owned())
                .on_click(cx.listener(move |view, _, _, cx| view.navigate_path(&path, cx))),
            );
        }
        list
    }

    pub(super) fn render_code_results(&self, cx: &mut Context<'_, Self>) -> Scrollable<Div> {
        self.render_matches(
            MatchResults {
                matches: &self.code_results,
                query_empty: self.code_query.read(cx).value().is_empty(),
                empty: "No code matches",
                kind: "code",
            },
            cx,
        )
    }

    pub(super) fn render_file_results(&self, cx: &mut Context<'_, Self>) -> Scrollable<Div> {
        if self.selected_file(cx).is_none() {
            return result_list().child(empty_message("Select a code file on the canvas", cx));
        }
        self.render_matches(
            MatchResults {
                matches: &self.file_results,
                query_empty: self.file_query.read(cx).value().is_empty(),
                empty: "No matches in the selected file",
                kind: "file",
            },
            cx,
        )
    }

    fn render_matches(
        &self,
        input: MatchResults<'_>,
        cx: &mut Context<'_, Self>,
    ) -> Scrollable<Div> {
        let mut list = result_list();
        if input.matches.is_empty() && !input.query_empty {
            list = list.child(empty_message(input.empty, cx));
        }
        for found in input.matches {
            list = list.child(match_button(found, input.kind, cx));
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
    let (root, path) = match node {
        NodeId::File(file) => (file.root(), file.path()),
        NodeId::Folder(folder) => (folder.root(), folder.path()),
    };
    let mut prefix = path.as_str();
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

fn match_button(found: &CodeMatch, kind: &'static str, cx: &mut Context<'_, CodeView>) -> Button {
    let location = found.location();
    let label = format!("{}:{}", location.file().path().as_str(), found.line().get());
    Button::new(SharedString::from(format!(
        "search-{kind}:{}:{}",
        location.file().path().as_str(),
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
