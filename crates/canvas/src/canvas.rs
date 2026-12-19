mod camera;
mod card_source;
mod command;
mod context;
mod controls;
mod diff;
mod diff_paint;
mod edge;
mod edge_geometry;
mod expansion;
mod filter;
mod folder_frames;
mod geometry;
mod graph_labels;
mod index;
mod interaction;
mod lens;
mod navigation;
mod node;
mod palette;
mod primitives;
mod scene;
mod selection;
mod snapshot;
mod source;
mod state;
mod status;
mod surface;
mod symbol_blocks;
mod view;
mod visibility;
pub use visibility::WorkspaceVisibility;

pub use camera::{Camera, CanvasDelta};
pub use card_source::{CodeRow, CodeSide};
pub use command::CanvasCommand;
pub use context::{CanvasContextRequested, CanvasContextTarget};
pub use diff::{DiffCell, DiffHunk, DiffKind, DiffMode, DiffOptions, DiffRow, DiffRows};
pub use expansion::{ExpansionState, FolderId};
pub use filter::{CanvasFilters, DisplayFilters, LayoutFilters};
pub use geometry::{CanvasPoint, CanvasRect, Viewport};
pub use lens::{CanvasLens, LensMetric};
pub use palette::code_paper;
pub use primitives::{NodeDetail, RenderEdge, RenderNode};
pub use scene::{CanvasContent, CanvasMode, CanvasScene, CanvasSceneError, CanvasVisibility};
pub use selection::Selection;
use snapshot::Prepare;
pub use snapshot::RenderSnapshot;
pub use source::{LineChange, SourceExcerpt, SourceLine, SourceSpan, SpanRef, Spans, SyntaxRole};
pub use state::{CanvasState, CanvasTool};
pub use symbol_blocks::{BlockPressed, CodeBlock, CodeCard};
pub use view::{CanvasStatus, CanvasView, OpenQuickSettings, bind_keys};

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

#[cfg(test)]
fn test_root() -> codeview_model::RootId {
    let uuid = "00000000-0000-0000-0000-000000000000"
        .parse()
        .expect("нулевой UUID тестового корня");
    codeview_model::RootId::from_uuid(uuid)
}
