use std::sync::Arc;

use anyhow::Context as _;
use codeview_canvas::CodeSide;
use codeview_graph::StaticGraph;
use codeview_lsp::{QueryOutcome, ServerState};
use codeview_model::{FileId, RootId, RootRevision};
use codeview_persistence::WorkspaceRoot;
use codeview_workspace::RevisionSnapshot;
use gpui_kit::Context;

use super::{CodeView, LspWorkspace, PreparedDocument, SymbolTarget};
use crate::app::{
    git_lines::{DiffRevision, GitOid},
    lsp_workspace::HistoricalProject,
};

enum Request {
    Working {
        snapshot: Arc<RevisionSnapshot>,
        graph: Option<Arc<StaticGraph>>,
    },
    Commit(WorkspaceRoot, GitOid),
}

pub(super) struct SelectionInput {
    text: Arc<str>,
    side: CodeSide,
    displayed: RootRevision,
    request: Request,
}

#[derive(Debug, Clone)]
pub(in crate::app) enum AnswerOrigin {
    Working(RootRevision),
    Commit(Arc<HistoricalProject>),
}

#[derive(Debug, Clone)]
pub(in crate::app) struct AnswerScope {
    side: CodeSide,
    displayed: RootRevision,
    origin: AnswerOrigin,
}

impl SelectionInput {
    pub(super) const fn is_working(&self) -> bool {
        matches!(&self.request, Request::Working { .. })
    }

    pub(super) async fn prepare(
        self,
        lsp: &LspWorkspace,
        file: &FileId,
    ) -> anyhow::Result<(PreparedDocument, AnswerScope)> {
        let Self {
            text,
            side,
            displayed,
            request,
        } = self;
        let (document, origin) = match request {
            Request::Working { snapshot, graph } => {
                let (document, revision) = lsp
                    .prepare_selection((file, text), (&snapshot, graph.as_deref()))
                    .await?;
                (document, AnswerOrigin::Working(revision))
            }
            Request::Commit(root, oid) => {
                let historical = lsp.prepare_historical((root, oid), (file, &text)).await?;
                (
                    historical.document,
                    AnswerOrigin::Commit(historical.project),
                )
            }
        };
        Ok((
            document,
            AnswerScope {
                side,
                displayed,
                origin,
            },
        ))
    }
}

impl AnswerScope {
    pub(crate) const fn origin(&self) -> &AnswerOrigin {
        &self.origin
    }

    pub(super) fn clean_locations(&self, outcome: &mut QueryOutcome) {
        if let AnswerOrigin::Commit(project) = &self.origin {
            project.clean_locations(outcome);
        }
    }

    pub(crate) const fn query_revision(&self) -> RootRevision {
        match self.origin {
            AnswerOrigin::Working(revision) => revision,
            AnswerOrigin::Commit(_) => RootRevision::INITIAL,
        }
    }

    pub(crate) fn is_current(&self, view: &CodeView, root: RootId) -> bool {
        let Some(snapshot) = &view.snapshot else {
            return false;
        };
        if snapshot.root_revision_for(root) != Some(self.displayed) {
            return false;
        }
        let revision = view.side_revision(root, self.side);
        match &self.origin {
            AnswerOrigin::Working(expected) => {
                revision == Some(DiffRevision::Working(*expected))
                    && view.working_snapshot(root, *expected).is_some()
            }
            AnswerOrigin::Commit(project) => {
                matches!(revision, Some(DiffRevision::Commit(oid)) if &oid == project.commit())
            }
        }
    }
}

impl CodeView {
    fn side_revision(&self, root: RootId, side: CodeSide) -> Option<DiffRevision> {
        if let Some(revision) = self.changes.data.source_revision(root, side) {
            return Some(revision.clone());
        }
        let snapshot = self.snapshot.as_ref()?;
        (side == CodeSide::Current)
            .then(|| snapshot.root_revision_for(root))
            .flatten()
            .map(DiffRevision::Working)
    }

    pub(super) fn selection_input(
        &self,
        target: &SymbolTarget,
        cx: &Context<'_, Self>,
    ) -> anyhow::Result<SelectionInput> {
        let file = target.id().file();
        let root = file.root();
        let side = target.side();
        let snapshot = self.snapshot.as_ref().context("Нет снимка сравнения")?;
        let displayed = snapshot
            .root_revision_for(root)
            .context("В снимке нет корня файла")?;
        let text = self
            .side_text(file, side)
            .context("На этой стороне нет исходного текста")?;
        if side == CodeSide::Base {
            let canvas = self.canvas.read(cx);
            let excerpt = canvas
                .base_source_excerpt(file)
                .and_then(|source| source.document());
            anyhow::ensure!(
                excerpt == Some(text),
                "На холсте показана другая версия исходника"
            );
        }
        let request = match self.side_revision(root, side) {
            Some(DiffRevision::Working(revision)) => {
                // На левой стороне нужен граф рабочего снимка, а не правого коммита.
                let live = self
                    .working_snapshot(root, revision)
                    .context("Рабочий снимок изменился")?;
                let live_text = live
                    .source()
                    .get_file(file)
                    .and_then(|source| source.text().ok());
                anyhow::ensure!(
                    live_text == Some(text),
                    "Текст diff не совпадает с рабочим файлом"
                );
                let graph = (side == CodeSide::Current).then(|| Arc::clone(&self.source_graph));
                Request::Working {
                    snapshot: live,
                    graph,
                }
            }
            Some(DiffRevision::Commit(oid)) => {
                let root = snapshot
                    .roots()
                    .iter()
                    .find(|folder| folder.id() == root)
                    .context("В снимке нет корня Git")?;
                Request::Commit(root.clone(), oid)
            }
            Some(DiffRevision::Empty) | None => {
                anyhow::bail!("На этой стороне нет ревизии для LSP")
            }
        };
        Ok(SelectionInput {
            text: Arc::clone(text),
            side,
            displayed,
            request,
        })
    }

    pub(crate) fn working_snapshot(
        &self,
        root: RootId,
        revision: RootRevision,
    ) -> Option<Arc<RevisionSnapshot>> {
        let snapshot = self.coordinator_for(root)?.snapshot();
        (snapshot.root_revision() == revision).then_some(snapshot)
    }

    pub(crate) fn side_text(&self, file: &FileId, side: CodeSide) -> Option<&Arc<str>> {
        match side {
            CodeSide::Base => self
                .changes
                .data
                .files
                .get(file)
                .map_or_else(|| self.documents.get(file), |change| change.base.as_ref()),
            CodeSide::Current => self.documents.get(file),
            _ => None,
        }
    }

    pub(crate) fn symbol_server_reason(
        &self,
        (file, side): (&FileId, CodeSide),
    ) -> Option<&'static str> {
        let root = file.root();
        let revision = self.side_revision(root, side);
        match revision {
            None | Some(DiffRevision::Empty) => return Some("На этой стороне нет ревизии для LSP"),
            Some(DiffRevision::Working(revision))
                if self.working_snapshot(root, revision).is_none() =>
            {
                return Some("Рабочий снимок изменился");
            }
            Some(DiffRevision::Working(_) | DiffRevision::Commit(_)) => {}
        }
        let Some(language) = super::language_for(file) else {
            return Some("Для файла нет языкового сервера");
        };
        if self.lsp_for(root).is_none() {
            return Some("Языковой сервер недоступен");
        }
        if matches!(revision, Some(DiffRevision::Working(_))) {
            match self
                .servers_for(root)
                .and_then(|servers| servers.get(&language))
            {
                Some(ServerState::NotInstalled) => return Some("Language server not installed"),
                Some(ServerState::Failed { .. }) => return Some("Language server failed"),
                _ => {}
            }
        }
        self.selection_server_error((root, language))
    }
}
