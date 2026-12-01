use std::cmp::Reverse;

use codeview_graph::NodeId;
use gpui_kit::{component::ActiveTheme, *};
use rstar::{AABB, RTree, primitives::Rectangle};

use crate::{
    CanvasPoint, CanvasRect, RenderNode, Viewport,
    index::envelope,
    node::{HEADER_REMS, label_size, label_width, render_label},
};

pub(super) fn render(
    nodes: &[RenderNode],
    viewport: Viewport,
    window: &Window,
    cx: &App,
) -> Vec<Div> {
    let rem = window.rem_size();
    let style = window.text_style();
    resolve(nodes, viewport.bounds(), rem, |node| {
        let title = label_title(node);
        let run = style.to_run(title.len());
        let line = window
            .text_system()
            .shape_line(title.clone(), label_size(rem), &[run], None);
        (title, line.width().ceil())
    })
    .into_iter()
    .map(|(node, title, bounds)| {
        let theme = cx.theme();
        let background = if matches!(node.id(), NodeId::File(_)) {
            theme.popover
        } else {
            theme.secondary
        };
        div()
            .absolute()
            .left(px(bounds.origin().x()))
            .top(px(bounds.origin().y()))
            .w(px(bounds.width()))
            .bg(background)
            .text_color(theme.foreground)
            .child(render_label(node, title, cx))
    })
    .collect()
}

fn label_title(node: &RenderNode) -> SharedString {
    if matches!(node.id(), NodeId::Folder(_)) {
        format!("{}/", node.label()).into()
    } else {
        node.label().to_owned().into()
    }
}

fn candidate(node: &RenderNode, viewport: CanvasRect, rem: Pixels) -> Option<(CanvasPoint, f32)> {
    let height = f32::from(rem * HEADER_REMS);
    let inset = node.graph_zoom?.min(1.0);
    let frame = node.bounds();
    let folder = matches!(node.id(), NodeId::Folder(_));
    let anchor = CanvasPoint::new(
        frame.origin().x() + inset,
        if folder {
            frame.origin().y() - height
        } else {
            frame.origin().y() + inset
        },
    );
    let available = if folder {
        viewport.right() - anchor.x()
    } else {
        (frame.right() - inset).min(viewport.right()) - anchor.x()
    };
    let bottom = if folder {
        viewport.bottom()
    } else {
        (frame.bottom() - inset).min(viewport.bottom())
    };
    if !viewport.contains(anchor)
        || anchor.y() + height > bottom
        || available < f32::from(label_width(node, px(0.0), rem))
    {
        return None;
    }
    Some((anchor, available))
}

fn resolve<T>(
    nodes: &[RenderNode],
    viewport: CanvasRect,
    rem: Pixels,
    measure: impl Fn(&RenderNode) -> (T, Pixels),
) -> Vec<(&RenderNode, T, CanvasRect)> {
    let height = f32::from(rem * HEADER_REMS);
    let mut candidates: Vec<_> = nodes
        .iter()
        .filter_map(|node| {
            candidate(node, viewport, rem).map(|(anchor, available)| (node, anchor, available))
        })
        .collect();
    // Имена папок важнее файлов; внутри одного уровня выделенное идёт первым.
    candidates.sort_unstable_by_key(|(node, _, _)| {
        (
            matches!(node.id(), NodeId::File(_)),
            Reverse(node.is_selected()),
            node.depth(),
            node.id(),
        )
    });

    let mut occupied = RTree::<Rectangle<[f32; 2]>>::new();
    let mut accepted = Vec::new();
    for (node, anchor, available) in candidates {
        if occupied
            .locate_in_envelope_intersecting(&AABB::from_point([anchor.x(), anchor.y()]))
            .next()
            .is_some()
        {
            continue;
        }
        let (title, extent) = measure(node);
        let width = f32::from(label_width(node, extent, rem));
        if width > available {
            continue;
        }
        let bounds = CanvasRect::new(anchor, width, height);
        let region = envelope(bounds);
        if occupied
            .locate_in_envelope_intersecting(&region)
            .next()
            .is_none()
        {
            occupied.insert(Rectangle::from_aabb(region));
            accepted.push((node, title, bounds));
        }
    }
    accepted
}

#[cfg(test)]
mod tests {
    use super::resolve;
    use crate::{CanvasPoint, CanvasRect, NodeDetail, RenderNode, Viewport};
    use codeview_graph::{FolderId, NodeId};
    use codeview_model::{FileId, RootId};
    use gpui_kit::px;
    use std::sync::Arc;

    fn node(path: &str, x: f32, zoom: f32) -> RenderNode {
        let root = RootId::from_uuid(Default::default());
        let path_id = path.parse().expect("valid fixture path");
        let id = if path.ends_with(".rs") {
            NodeId::File(FileId::new(root, path_id))
        } else {
            NodeId::Folder(FolderId::new(root, path_id))
        };
        RenderNode {
            id,
            bounds: CanvasRect::new(CanvasPoint::new(x * zoom, 40.0), 320.0 * zoom, 100.0 * zoom),
            label: Arc::from(path),
            detail: NodeDetail::Label,
            graph_zoom: Some(zoom),
            depth: path.matches('/').count(),
            selected: false,
            collapsed: false,
            source: None,
        }
    }

    #[test]
    fn overlapping_folder_and_sibling_labels_leave_only_the_highest_priority() {
        let mut nodes = [
            node("app", 50.0, 1.0),
            node("app/src", 60.0, 1.0),
            node("model/src", 0.0, 1.0),
        ];
        let visible = |nodes: &[RenderNode]| {
            resolve(
                nodes,
                Viewport::new(500.0, 300.0).bounds(),
                px(16.0),
                |node| (node.id().clone(), px(64.0)),
            )
            .into_iter()
            .map(|(_, id, _)| id)
            .collect::<Vec<_>>()
        };
        assert_eq!(visible(&nodes), [nodes.first().expect("app").id().clone()]);
        let selected = nodes.last_mut().expect("model/src");
        selected.selected = true;
        let id = selected.id().clone();
        assert_eq!(visible(&nodes), [id]);
    }

    #[test]
    fn overview_folder_label_sits_above_frame_and_can_extend_past_its_width() {
        let nodes = [node("docs", 50.0, 0.1)];
        let labels = resolve(
            &nodes,
            Viewport::new(500.0, 300.0).bounds(),
            px(16.0),
            |_| ("docs/", px(40.0)),
        );
        let (_, title, bounds) = labels.first().expect("visible overview folder label");
        assert_eq!(*title, "docs/");
        assert_eq!(bounds.bottom(), nodes[0].bounds().origin().y());
        assert!(bounds.right() > nodes[0].bounds().right());
    }

    #[test]
    fn folder_name_wins_collision_with_selected_file_name() {
        let mut nodes = [node("main.rs", 50.0, 0.65), node("app/src", 50.0, 0.65)];
        nodes[0].selected = true;
        nodes[1].bounds = CanvasRect::new(CanvasPoint::new(32.5, 64.0), 208.0, 65.0);
        let labels = resolve(
            &nodes,
            Viewport::new(500.0, 300.0).bounds(),
            px(16.0),
            |node| (node.id().clone(), px(64.0)),
        );
        assert_eq!(labels.len(), 1);
        assert_eq!(
            labels.first().expect("one accepted label").0.id(),
            nodes[1].id()
        );
    }

    #[test]
    fn file_name_fits_at_medium_zoom_without_shrinking_and_is_absent_at_far_zoom() {
        let viewport = Viewport::new(500.0, 300.0).bounds();
        for zoom in [0.35, 0.65] {
            let nodes = [node("main.rs", 0.0, zoom)];
            let labels = resolve(&nodes, viewport, px(16.0), |_| ("main.rs", px(54.0)));
            let (_, name, bounds) = labels.first().expect("visible file label");
            assert_eq!(
                (*name, bounds.width(), bounds.height()),
                ("main.rs", 70.0, 24.0)
            );
        }
        let distant = [node("main.rs", 0.0, 0.1)];
        assert!(
            resolve(&distant, viewport, px(16.0), |_| -> ((), _) {
                panic!("must cull before shaping")
            })
            .is_empty()
        );
    }
}
