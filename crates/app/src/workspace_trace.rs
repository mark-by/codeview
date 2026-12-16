use std::{sync::OnceLock, time::Instant};

use codeview_canvas::CanvasStatus;
use codeview_workspace::{OperationStage, WorkspaceStatus};
use gpui_kit::App;

use crate::CodeView;

impl CodeView {
    #[expect(clippy::print_stderr, reason = "явно включённая диагностика загрузки")]
    pub(super) fn trace_workspace(&self, event: &str, cx: &App) {
        static START: OnceLock<Option<Instant>> = OnceLock::new();
        let Some(start) = START.get_or_init(|| {
            std::env::var_os("CODEVIEW_WORKSPACE_TRACE")
                .is_some_and(|value| value == "1")
                .then(Instant::now)
        }) else {
            return;
        };
        let current = self.snapshot.as_ref();
        let status = current.map(|snapshot| format!("\"{}\"", stage_name(snapshot.status())));
        let canvas = self.canvas.read(cx);
        let visible = canvas.snapshot();
        eprintln!(
            "workspace_trace pid={} elapsed_us={} event={event} source_rev={} graph_rev={} files={} stage={} applied={} canvas={} layout_rev={} nodes={} edges={}",
            std::process::id(),
            start.elapsed().as_micros(),
            optional(current.map(|snapshot| snapshot.root_revision().get())),
            optional(current.map(|snapshot| snapshot.graph().revision().get())),
            current.map_or(0, |snapshot| snapshot.source().len()),
            optional(status),
            optional(self.prepared_revision.map(|(source, graph)| format!(
                "({}, {})",
                source.get(),
                graph.get()
            ))),
            canvas_status_name(canvas.status()),
            optional(visible.map(|snapshot| snapshot.revision().get())),
            visible.map_or(0, |snapshot| snapshot.nodes().len()),
            visible.map_or(0, |snapshot| snapshot.edges().len()),
        );
    }
}

fn optional(value: Option<impl std::fmt::Display>) -> String {
    value.map_or_else(|| "None".to_owned(), |value| format!("Some({value})"))
}

const fn stage_name(status: &WorkspaceStatus) -> &'static str {
    match status {
        WorkspaceStatus::Loading(progress) => match progress.stage() {
            OperationStage::Scanning => "Scanning",
            OperationStage::Analyzing => "Analyzing",
            OperationStage::Resolving => "Resolving",
            OperationStage::Persisting => "Persisting",
            OperationStage::Inventory => "Inventory",
            _ => "Unknown",
        },
        WorkspaceStatus::Ready { .. } => "Ready",
        WorkspaceStatus::Partial { .. } => "Partial",
        WorkspaceStatus::Failed { .. } => "Failed",
        WorkspaceStatus::Cancelled { .. } => "Cancelled",
        _ => "Unknown",
    }
}

const fn canvas_status_name(status: CanvasStatus) -> &'static str {
    match status {
        CanvasStatus::Empty => "Empty",
        CanvasStatus::Loading => "Loading",
        CanvasStatus::Ready => "Ready",
        CanvasStatus::Error => "Error",
        _ => "Unknown",
    }
}
