use std::{sync::OnceLock, time::Instant};

use codeview_workspace::WorkspaceStatus;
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
        let status = current.map(|snapshot| match snapshot.status() {
            WorkspaceStatus::Loading(progress) => format!("{:?}", progress.stage()),
            status => format!("{status:?}")
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_owned(),
        });
        let canvas = self.canvas.read(cx);
        let visible = canvas.snapshot();
        eprintln!(
            "workspace_trace pid={} elapsed_us={} event={event} source_rev={:?} graph_rev={:?} files={} stage={status:?} applied={:?} canvas={:?} layout_rev={:?} nodes={} edges={}",
            std::process::id(),
            start.elapsed().as_micros(),
            current.map(|snapshot| snapshot.root_revision().get()),
            current.map(|snapshot| snapshot.graph().revision().get()),
            current.map_or(0, |snapshot| snapshot.source().len()),
            self.prepared_revision
                .map(|(source, graph)| (source.get(), graph.get())),
            canvas.status(),
            visible.map(|snapshot| snapshot.revision().get()),
            visible.map_or(0, |snapshot| snapshot.nodes().len()),
            visible.map_or(0, |snapshot| snapshot.edges().len()),
        );
    }
}
