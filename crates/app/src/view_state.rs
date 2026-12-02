use codeview_canvas::{
    CanvasDelta, CanvasMode, CanvasStatus, CanvasView, DisplayFilters, ExpansionState,
};
use codeview_graph::FolderId;
use codeview_model::{FileId, RelativePath};
use codeview_persistence::{
    Panel, PanelStates, WorkspaceFilters, WorkspaceMode, WorkspaceSettings,
};
use gpui_kit::Context;

use super::shell::{CodeView, NavigationSection};

const HIDE_DEPENDENCIES_FILTER: &str = "hide-dependencies";
const CODE_ONLY_FILTER: &str = "code-files-only";

impl CodeView {
    pub(super) fn restore_panels(&mut self, settings: &WorkspaceSettings) {
        let panels = settings.panels();
        if all_hidden(panels) {
            self.left_visible = true;
            self.right_visible = true;
            self.navigation = NavigationSection::LocalFiles;
            return;
        }
        self.left_visible =
            panels.is_visible(Panel::LocalFiles) || panels.is_visible(Panel::TreeMap);
        self.right_visible = panels.is_visible(Panel::Layout)
            || panels.is_visible(Panel::Edges)
            || panels.is_visible(Panel::SelectedSymbols)
            || panels.is_visible(Panel::LanguageServers);
        self.navigation = if panels.is_visible(Panel::TreeMap) {
            NavigationSection::TreeMap
        } else {
            NavigationSection::LocalFiles
        };
    }

    pub(super) fn restore_canvas_state(canvas: &mut CanvasView, settings: &WorkspaceSettings) {
        let display = canvas.state_mut().filters_mut().display_mut();
        display.set_dependencies_visible(
            !settings
                .filters()
                .display()
                .is_active(HIDE_DEPENDENCIES_FILTER),
        );
        display.set_ordinary_edge_limit(
            settings
                .filters()
                .ordinary_edge_limit()
                .unwrap_or_else(|| DisplayFilters::default().ordinary_edge_limit()),
        );
        canvas
            .state_mut()
            .filters_mut()
            .layout_mut()
            .set_code_files_only(settings.filters().layout().is_active(CODE_ONLY_FILTER));
    }

    pub(super) fn restored_mode(mode: WorkspaceMode) -> CanvasMode {
        match mode {
            WorkspaceMode::CodeGraph => CanvasMode::Graph,
            WorkspaceMode::TreeMap => CanvasMode::TreeMap,
            _ => {
                tracing::warn!("unknown persisted workspace mode; using code graph");
                CanvasMode::Graph
            }
        }
    }

    pub(super) fn restore_camera(
        target: &mut codeview_canvas::Camera,
        camera: codeview_persistence::Camera,
    ) {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "canvas camera uses f32 while durable settings use f64"
        )]
        let zoom = camera.zoom() as f32;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "canvas camera uses f32 while durable settings use f64"
        )]
        let pan = CanvasDelta::new(camera.pan_x() as f32, camera.pan_y() as f32);
        let mut restored = codeview_canvas::Camera::default();
        if restored.zoom_by(zoom) && restored.pan_by(pan) {
            *target = restored;
        } else {
            tracing::warn!("saved camera is outside the canvas coordinate range");
        }
    }

    pub(super) fn view_state_changed(&mut self, cx: &mut Context<'_, Self>) {
        let canvas = self.canvas.read(cx);
        if self.restore_view || canvas.status() != CanvasStatus::Ready {
            return;
        }
        let Some(mut settings) = self.settings.clone() else {
            return;
        };
        settings.set_mode(match canvas.mode() {
            CanvasMode::Graph => WorkspaceMode::CodeGraph,
            CanvasMode::TreeMap => WorkspaceMode::TreeMap,
        });
        let camera = canvas.state().camera();
        let camera = match codeview_persistence::Camera::new(
            f64::from(camera.offset().x()),
            f64::from(camera.offset().y()),
            f64::from(camera.zoom()),
        ) {
            Ok(camera) => camera,
            Err(error) => {
                self.error = Some(error.to_string().into());
                return;
            }
        };
        settings.set_camera(camera);
        save_expansion(&mut settings, canvas);
        save_filters(settings.filters_mut(), canvas);
        save_panels(
            settings.panels_mut(),
            self.left_visible,
            self.right_visible,
            self.navigation,
        );
        if self.last_persisted.as_ref() == Some(&settings) {
            return;
        }
        if let Err(error) = self.runtime.persist(settings.clone()) {
            self.error = Some(error.into());
        } else {
            self.last_persisted = Some(settings.clone());
        }
        self.settings = Some(settings);
        cx.notify();
    }
}

pub(super) enum SnapshotExpansion<'a> {
    Retain,
    Fresh,
    Restore(&'a WorkspaceSettings),
}

impl<'a> SnapshotExpansion<'a> {
    pub(super) const fn new(first_open: bool, saved: Option<&'a WorkspaceSettings>) -> Self {
        match (first_open, saved) {
            (false, _) => Self::Retain,
            (true, None) => Self::Fresh,
            (true, Some(settings)) => Self::Restore(settings),
        }
    }
}

pub(super) fn apply_snapshot_expansion<'a>(
    expansion: &mut ExpansionState,
    files: impl Iterator<Item = &'a FileId>,
    policy: SnapshotExpansion<'_>,
) {
    match policy {
        SnapshotExpansion::Retain => return,
        SnapshotExpansion::Fresh => {}
        SnapshotExpansion::Restore(settings) => {
            expansion.clear();
            for path in settings.expansion().paths() {
                expansion.expand(FolderId::new(settings.root().id(), path.clone()));
            }
            return;
        }
    }
    expansion.clear();
    for file in files {
        for path in parent_paths(file.path()) {
            expansion.expand(FolderId::new(file.root(), path));
        }
    }
}

fn all_hidden(panels: &PanelStates) -> bool {
    [
        Panel::LocalFiles,
        Panel::TreeMap,
        Panel::Layout,
        Panel::Edges,
        Panel::SelectedSymbols,
        Panel::LanguageServers,
    ]
    .into_iter()
    .all(|panel| !panels.is_visible(panel))
}

fn parent_paths(path: &RelativePath) -> Vec<RelativePath> {
    path.as_str()
        .match_indices('/')
        .filter_map(|(end, _)| RelativePath::new(path.as_str().get(..end)?).ok())
        .collect()
}

fn save_expansion(settings: &mut WorkspaceSettings, canvas: &CanvasView) {
    let saved = settings.expansion_mut();
    *saved = Default::default();
    for folder in canvas.state().expansion().folders() {
        saved.expand(folder.path().clone());
    }
}

fn save_filters(filters: &mut WorkspaceFilters, canvas: &CanvasView) {
    let display = canvas.state().filters().display();
    let limit = display.ordinary_edge_limit();
    filters.set_ordinary_edge_limit(
        (limit != DisplayFilters::default().ordinary_edge_limit()).then_some(limit),
    );
    if !display.dependencies_visible() {
        filters.display_mut().activate(HIDE_DEPENDENCIES_FILTER);
    } else {
        filters.display_mut().deactivate(HIDE_DEPENDENCIES_FILTER);
    }
    if canvas.state().filters().layout().code_files_only() {
        filters.layout_mut().activate(CODE_ONLY_FILTER);
    } else {
        filters.layout_mut().deactivate(CODE_ONLY_FILTER);
    }
}

fn save_panels(panels: &mut PanelStates, left: bool, right: bool, navigation: NavigationSection) {
    panels.set_visible(
        Panel::LocalFiles,
        left && navigation == NavigationSection::LocalFiles,
    );
    panels.set_visible(
        Panel::TreeMap,
        left && navigation == NavigationSection::TreeMap,
    );
    panels.set_visible(Panel::Layout, right);
    panels.set_visible(Panel::Edges, right);
    panels.set_visible(Panel::SelectedSymbols, right);
    panels.set_visible(Panel::LanguageServers, right);
}
