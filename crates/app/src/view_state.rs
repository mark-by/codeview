use codeview_canvas::{
    CanvasDelta, CanvasMode, CanvasPoint, CanvasStatus, CanvasView, DiffMode, DiffOptions,
    DisplayFilters, ExpansionState,
};
use codeview_graph::FolderId;
use codeview_model::{FileId, RelativePath};
use codeview_persistence::{
    DiffStyle, Panel, PanelStates, WorkspaceFilters, WorkspaceMode, WorkspaceSettings,
};
use gpui_kit::Context;

use super::shell::{CodeView, NavigationSection};

#[cfg(test)]
mod tests;

const HIDE_DEPENDENCIES_FILTER: &str = "hide-dependencies";
const HIDE_INCOMING: &str = "hide-incoming";
const HIDE_OUTGOING: &str = "hide-outgoing";
const SELECTED_PATHS: &str = "only-selected-paths";
const HIDE_FILE_NAMES: &str = "hide-file-names";
const NO_HIGHLIGHT: &str = "no-connection-highlight";
const CODE_ONLY_FILTER: &str = "code-files-only";
const FOLDED_FILES: &str = "folded-files";

impl CodeView {
    pub(super) fn restore_file_display(
        &mut self,
        filters: &WorkspaceFilters,
        cx: &mut Context<'_, Self>,
    ) {
        let comparison = filters.comparison;
        self.restore_tree_filters(filters);
        let has_git = self.changes.has_git();
        self.changes.only_changed = has_git && comparison.only_changed;
        self.canvas.update(cx, |canvas, cx| {
            let mut options = DiffOptions::default();
            options.mode = match comparison.style {
                DiffStyle::Plain | DiffStyle::Changes => DiffMode::Changes,
                DiffStyle::Unified => DiffMode::Unified,
                DiffStyle::Split => DiffMode::Split,
                _ => DiffMode::default(),
            };
            options.highlight = comparison.style != DiffStyle::Plain;
            options.collapse = comparison.collapse;
            options.context = comparison.context.unwrap_or(options.context);
            canvas.set_diff_options(options, cx);
            canvas.set_diff_visible(has_git && comparison.visible, cx);
            canvas.set_folded(filters.layout().is_active(FOLDED_FILES), cx);
        });
    }

    pub(super) fn restore_panels(&mut self, settings: &WorkspaceSettings) {
        let panels = settings.panels();
        // Пустой набор означает первый запуск. Явно скрытая панель остаётся скрытой.
        self.left_visible = panels == &PanelStates::default()
            || panels.is_visible(Panel::LocalFiles)
            || panels.is_visible(Panel::TreeMap);
        self.navigation = NavigationSection::LocalFiles;
    }

    pub(super) fn restore_canvas_state(canvas: &mut CanvasView, settings: &WorkspaceSettings) {
        let display = canvas.state_mut().filters_mut().display_mut();
        let flags = settings.filters().display();
        display.set_dependencies_visible(!flags.is_active(HIDE_DEPENDENCIES_FILTER));
        display.set_incoming(!flags.is_active(HIDE_INCOMING));
        display.set_outgoing(!flags.is_active(HIDE_OUTGOING));
        display.set_only_selected_paths(flags.is_active(SELECTED_PATHS));
        display.set_show_file_names(!flags.is_active(HIDE_FILE_NAMES));
        display.set_highlight_selected_connections(!flags.is_active(NO_HIGHLIGHT));
        let depth = settings.filters().connection_depth().map_or_else(
            || DisplayFilters::default().depth(),
            std::num::NonZeroUsize::get,
        );
        display.set_depth(depth);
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
        anchor: CanvasPoint,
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
        if !target.restore_pose((pan, zoom), anchor) {
            tracing::warn!("saved camera is outside the canvas coordinate range");
        }
    }

    pub(super) fn view_state_changed(&mut self, cx: &mut Context<'_, Self>) {
        let canvas = self.canvas.read(cx);
        if self.workspace_load.restore_view
            || self.history.previewing()
            || self.settings.is_none()
            || canvas.status() != CanvasStatus::Ready
        {
            return;
        }
        let settings = match self.current_view_settings(canvas) {
            Ok(settings) => settings,
            Err(error) => {
                self.error = Some(error.into());
                return;
            }
        };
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

    pub(crate) fn current_view_settings(
        &self,
        canvas: &CanvasView,
    ) -> Result<WorkspaceSettings, String> {
        let mut settings = self.settings.clone().ok_or("Open a folder first")?;
        let (mode, state) = canvas.persistent_view();
        settings.set_mode(match mode {
            CanvasMode::Graph => WorkspaceMode::CodeGraph,
            CanvasMode::TreeMap => WorkspaceMode::TreeMap,
            unknown => {
                return Err(format!(
                    "Нельзя сохранить неизвестный режим холста: {unknown:?}"
                ));
            }
        });
        let camera = state.camera();
        let camera = codeview_persistence::Camera::new(
            f64::from(camera.offset().x()),
            f64::from(camera.offset().y()),
            f64::from(camera.zoom()),
        )
        .map_err(|error| error.to_string())?;
        settings.set_camera(camera);
        save_expansion(&mut settings, state.expansion());
        save_filters(settings.filters_mut(), state);
        self.save_tree_filters(settings.filters_mut());
        self.save_file_display(settings.filters_mut(), canvas)?;
        save_panels(settings.panels_mut(), self.left_visible);
        Ok(settings)
    }

    fn save_file_display(
        &self,
        filters: &mut WorkspaceFilters,
        canvas: &CanvasView,
    ) -> Result<(), String> {
        if canvas.folded() {
            filters.layout_mut().activate(FOLDED_FILES);
        } else {
            filters.layout_mut().deactivate(FOLDED_FILES);
        }
        if !self.changes.has_git() {
            return Ok(());
        }
        let options = canvas.diff_options();
        let saved = &mut filters.comparison;
        saved.visible = canvas.diff_visible();
        saved.only_changed = self.changes.only_changed;
        saved.style = match options.mode {
            DiffMode::Changes if !options.highlight => DiffStyle::Plain,
            DiffMode::Changes => DiffStyle::Changes,
            DiffMode::Unified => DiffStyle::Unified,
            DiffMode::Split => DiffStyle::Split,
            unknown => return Err(format!("Неизвестный режим сравнения: {unknown:?}")),
        };
        saved.collapse = options.collapse;
        saved.context =
            (options.context != DiffOptions::default().context).then_some(options.context);
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) enum SnapshotExpansion<'a> {
    Retain,
    Fresh,
    All,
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
        SnapshotExpansion::Retain => {}
        SnapshotExpansion::Fresh => {
            expansion.clear();
            for file in files {
                expand_file(expansion, file);
            }
        }
        SnapshotExpansion::All => {
            expansion.clear();
            for file in files {
                expand_paths(expansion, parent_paths(file));
            }
        }
        SnapshotExpansion::Restore(settings) => {
            expansion.clear();
            restore_expansion(expansion, files, settings);
        }
    }
}

fn restore_expansion<'a>(
    expansion: &mut ExpansionState,
    files: impl Iterator<Item = &'a FileId>,
    settings: &WorkspaceSettings,
) {
    let mut unsaved = std::collections::BTreeSet::new();
    for (root, saved) in settings.expansions() {
        if let Some(saved) = saved {
            expand_paths(
                expansion,
                saved.paths().map(|path| FolderId::new(root, path.clone())),
            );
        } else {
            unsaved.insert(root);
        }
    }
    if !unsaved.is_empty() {
        for file in files.filter(|file| unsaved.contains(&file.root())) {
            expand_file(expansion, file);
        }
    }
}

pub(super) fn expand_file(expansion: &mut ExpansionState, file: &FileId) {
    let paths = parent_paths(file).filter(|folder| {
        !matches!(
            folder.path().as_str().rsplit('/').next(),
            Some("vendor" | "node_modules")
        )
    });
    expand_paths(expansion, paths);
}

fn expand_paths(expansion: &mut ExpansionState, folders: impl Iterator<Item = FolderId>) {
    for folder in folders {
        expansion.expand(folder);
    }
}

fn parent_paths(file: &FileId) -> impl Iterator<Item = FolderId> {
    let path = file.path();
    path.as_str()
        .match_indices('/')
        .filter_map(move |(end, _)| RelativePath::new(path.as_str().get(..end)?).ok())
        .map(|path| FolderId::new(file.root(), path))
}

fn save_expansion(settings: &mut WorkspaceSettings, expansion: &ExpansionState) {
    settings.replace_expansions(
        expansion
            .folders()
            .map(|folder| (folder.root(), folder.path())),
    );
}

fn save_filters(filters: &mut WorkspaceFilters, state: &codeview_canvas::CanvasState) {
    let display = state.filters().display();
    let limit = display.ordinary_edge_limit();
    filters.set_ordinary_edge_limit(
        (limit != DisplayFilters::default().ordinary_edge_limit()).then_some(limit),
    );
    let depth = std::num::NonZeroUsize::new(display.depth())
        .filter(|depth| depth.get() != DisplayFilters::default().depth());
    filters.set_connection_depth(depth);
    for (flag, active) in [
        (HIDE_DEPENDENCIES_FILTER, !display.dependencies_visible()),
        (HIDE_INCOMING, !display.incoming()),
        (HIDE_OUTGOING, !display.outgoing()),
        (SELECTED_PATHS, display.only_selected_paths()),
        (HIDE_FILE_NAMES, !display.show_file_names()),
        (NO_HIGHLIGHT, !display.highlight_selected_connections()),
    ] {
        if active {
            filters.display_mut().activate(flag);
        } else {
            filters.display_mut().deactivate(flag);
        }
    }
    if state.filters().layout().code_files_only() {
        filters.layout_mut().activate(CODE_ONLY_FILTER);
    } else {
        filters.layout_mut().deactivate(CODE_ONLY_FILTER);
    }
}

fn save_panels(panels: &mut PanelStates, left: bool) {
    panels.set_visible(Panel::LocalFiles, left);
    panels.set_visible(Panel::TreeMap, false);
}
