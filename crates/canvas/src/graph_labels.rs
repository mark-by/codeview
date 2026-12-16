use std::cmp::Reverse;

use codeview_graph::{FolderId, NodeId};
use gpui_kit::{
    Context, Div, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement,
    Pixels, Role, SharedString, Size, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::ActiveTheme, div, px, rems, size,
};
use rstar::{RTree, primitives::Rectangle};

use crate::canvas::{
    CanvasPoint, CanvasRect, CanvasTool, CanvasView, RenderNode,
    index::envelope,
    node::{HEADER_REMS, label_size, label_width, render_label},
};

struct Label<'a, T> {
    node: &'a RenderNode,
    title: T,
    bounds: CanvasRect,
    opacity: f32,
}

pub(super) fn render(view: &CanvasView, window: &Window, cx: &Context<'_, CanvasView>) -> Vec<Div> {
    let Some(snapshot) = view.snapshot() else {
        return Vec::new();
    };
    let rem = window.rem_size();
    let style = window.text_style();
    let show_file_names = view.state().filters().display().show_file_names();
    let metrics = (view.viewport.bounds(), rem, show_file_names);
    resolve(snapshot.nodes(), metrics, |node| {
        let title = label_title(node);
        let run = style.to_run(title.len());
        let line = window
            .text_system()
            .shape_line(title.clone(), label_size(rem), &[run], None);
        (title, line.width().ceil())
    })
    .into_iter()
    .map(
        |Label {
             node,
             title,
             bounds,
             opacity,
         }| {
            let theme = cx.theme();
            let label = div()
                .absolute()
                .left(px(bounds.origin().x()))
                .top(px(bounds.origin().y()))
                .w(px(bounds.width()));
            match node.id().try_file() {
                Err(folder) => {
                    let parts = title.split_inclusive('/');
                    let count = parts.clone().count();
                    let text = div().flex().children(parts.enumerate().map(|(i, part)| {
                        folder_target(
                            div().child(part.to_owned()),
                            (folder, count.saturating_sub(i).saturating_sub(1)),
                            cx,
                        )
                    }));
                    let header = label.bg(theme.secondary).child(render_label(
                        node,
                        (text, view.diff_visible()),
                        cx,
                    ));
                    header.child(folder_toggle(folder, node.is_collapsed(), cx))
                }
                Ok(_) => label
                    .h(px(bounds.height()))
                    .flex()
                    .items_center()
                    .justify_center()
                    .whitespace_nowrap()
                    .text_size(label_size(rem))
                    .text_color(theme.foreground.opacity(opacity))
                    .child(title),
            }
        },
    )
    .collect()
}

fn folder_toggle(
    folder: &FolderId,
    collapsed: bool,
    cx: &Context<'_, CanvasView>,
) -> impl IntoElement + 'static {
    let folder = folder.clone();
    let path = folder.path().as_str();
    let action = if collapsed { "Expand" } else { "Collapse" };
    div()
        .id(SharedString::from(format!(
            "folder-toggle:{}:{path}",
            folder.root().as_uuid()
        )))
        .test_support()
        .role(Role::Button)
        .aria_label(format!("{action} {path}"))
        .absolute()
        .top_0()
        .left_0()
        .size(rems(HEADER_REMS))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(cx.listener(move |canvas, _, _, cx| {
            if canvas.state().tool() == CanvasTool::Select {
                canvas.toggle_folder(folder.clone(), cx);
            }
        }))
}

// Рамки одиночной цепочки совпадают. Сегменты нарисованной подписи
// сохраняют отдельные цели, не добавляя фиктивные полосы в мировую геометрию.
fn folder_target(
    element: Div,
    (folder, from_end): (&FolderId, usize),
    cx: &Context<'_, CanvasView>,
) -> Div {
    let folder = folder.clone();
    element.on_mouse_down(
        MouseButton::Left,
        cx.listener(move |canvas, event: &MouseDownEvent, window, cx| {
            if window.default_prevented()
                || canvas.state().tool() != CanvasTool::Select
                || event.modifiers.shift
            {
                return;
            }
            if let Some(target) = canvas
                .scene
                .as_ref()
                .map(|scene| scene.label_target(&folder, from_end))
            {
                canvas.press_node(
                    crate::canvas::interaction::NodePress::new(target, event, cx),
                    cx,
                );
                window.prevent_default();
            }
        }),
    )
}

fn label_title(node: &RenderNode) -> SharedString {
    if matches!(node.id(), NodeId::Folder(_)) {
        format!("{}/", node.label()).into()
    } else {
        node.label().to_owned().into()
    }
}

fn label_opacity(node: &RenderNode, rem: Pixels) -> f32 {
    if node.id().folder().is_some() {
        return 1.0;
    }
    // Ширина на экране важнее масштаба камеры и длины имени.
    let width_rems = node.bounds().width() / f32::from(rem);
    let fade_rems = if node.is_selected() { 1.0 } else { 2.0 };
    ((width_rems - 0.5) / fade_rems).clamp(0.0, 1.0)
}

fn label_bounds(node: &RenderNode, viewport: CanvasRect, extent: Size<f32>) -> Option<CanvasRect> {
    let Size { width, height } = extent;
    if width > viewport.width() {
        return None;
    }
    let frame = node.bounds();
    let inset = node.graph_zoom?.min(1.0);
    let x = frame.origin().x() + inset;
    let y = frame.origin().y() + inset;
    let above = frame.origin().y() - height;
    let anchor = if node.id().folder().is_some() {
        CanvasPoint::new(x, above)
    } else {
        let inside_x = x.max(viewport.origin().x());
        if inside_x + width <= (frame.right() - inset).min(viewport.right())
            && y + height <= frame.bottom() - inset
        {
            CanvasPoint::new(inside_x, y)
        } else {
            let center_x = width.mul_add(-0.5, frame.center().x());
            let left = viewport.origin().x();
            CanvasPoint::new(
                center_x.clamp(left, left + (viewport.width() - width)),
                above,
            )
        }
    };
    let bounds = CanvasRect::new(anchor, width, height);
    (viewport.contains(anchor)
        && viewport.contains(CanvasPoint::new(bounds.right(), bounds.bottom())))
    .then_some(bounds)
}

fn resolve<T>(
    nodes: &[RenderNode],
    (viewport, rem, show_file_names): (CanvasRect, Pixels, bool),
    measure: impl Fn(&RenderNode) -> (T, Pixels),
) -> Vec<Label<'_, T>> {
    let height = f32::from(rem) * HEADER_REMS;
    let mut candidates: Vec<_> = nodes
        .iter()
        .filter_map(|node| {
            node.graph_zoom?;
            if !show_file_names && matches!(node.id(), NodeId::File(_)) {
                return None;
            }
            let opacity = label_opacity(node, rem);
            (opacity > 0.0).then_some((node, opacity))
        })
        .collect();
    // Имена папок важнее файлов; внутри одного уровня выделенное идёт первым.
    candidates.sort_unstable_by_key(|(node, _)| {
        (
            matches!(node.id(), NodeId::File(_)),
            Reverse(node.is_selected()),
            node.depth(),
            node.id(),
        )
    });

    let mut occupied = RTree::<Rectangle<[f32; 2]>>::new();
    let mut accepted = Vec::new();
    for (node, opacity) in candidates {
        let (title, extent) = measure(node);
        let width = f32::from(label_width(node, extent, rem));
        let Some(bounds) = label_bounds(node, viewport, size(width, height)) else {
            continue;
        };
        let region = envelope(bounds);
        if occupied
            .locate_in_envelope_intersecting(&region)
            .next()
            .is_none()
        {
            occupied.insert(Rectangle::from_aabb(region));
            accepted.push(Label {
                node,
                title,
                bounds,
                opacity,
            });
        }
    }
    accepted
}

#[cfg(test)]
mod tests {
    use super::{Label, resolve};
    use crate::{CanvasPoint, CanvasRect, NodeDetail, RenderNode, Viewport};
    use codeview_graph::{FolderId, NodeId};
    use codeview_model::FileId;
    use gpui_kit::px;
    use std::sync::Arc;

    fn node(path: &str, x: f32, zoom: f32) -> RenderNode {
        let root = crate::canvas::test_root();
        let path_id = path.parse().expect("valid fixture path");
        let id = if path.rsplit_once('.').is_some_and(|(_, ext)| ext == "rs") {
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
            dirty_folder: false,
            source: None,
            dependency_rows: None,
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
                (Viewport::new(500.0, 300.0).bounds(), px(16.0), true),
                |node| (node.id().clone(), px(64.0)),
            )
            .into_iter()
            .map(|label| label.title)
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
            (Viewport::new(500.0, 300.0).bounds(), px(16.0), true),
            |_| ("docs/", px(40.0)),
        );
        let Label { title, bounds, .. } = labels.first().expect("visible overview folder label");
        assert_eq!(*title, "docs/");
        assert_eq!(bounds.bottom(), nodes[0].bounds().origin().y());
        assert!(bounds.right() > nodes[0].bounds().right());
    }

    #[test]
    fn folder_name_wins_collision_with_selected_file_name() {
        let mut nodes = [node("main.rs", 50.0, 0.65), node("app/src", 50.0, 0.65)];
        nodes[0].selected = true;
        for (file_width, folder_top) in [(208.0, 64.0), (64.0, 40.0)] {
            nodes[0].bounds = CanvasRect::new(CanvasPoint::new(32.5, 40.0), file_width, 65.0);
            nodes[1].bounds = CanvasRect::new(CanvasPoint::new(32.5, folder_top), 208.0, 65.0);
            let labels = resolve(
                &nodes,
                (Viewport::new(500.0, 300.0).bounds(), px(16.0), true),
                |_| ((), px(64.0)),
            );
            assert_eq!(labels.len(), 1);
            assert_eq!(
                labels.first().expect("one accepted label").node.id(),
                nodes[1].id()
            );
        }
    }

    #[test]
    fn file_name_fits_at_medium_zoom_without_shrinking_and_is_absent_at_far_zoom() {
        let viewport = Viewport::new(500.0, 300.0).bounds();
        for zoom in [0.35, 0.65] {
            let nodes = [node("main.rs", 0.0, zoom)];
            let labels = resolve(&nodes, (viewport, px(16.0), true), |_| {
                ("main.rs", px(54.0))
            });
            let Label { title, bounds, .. } = labels.first().expect("visible file label");
            assert_eq!(
                (*title, bounds.width(), bounds.height()),
                ("main.rs", 70.0, 24.0)
            );
        }
        let distant = [node("main.rs", 0.0, 0.02)];
        assert!(
            resolve(&distant, (viewport, px(16.0), true), |_| -> ((), _) {
                panic!("must cull before shaping")
            })
            .is_empty()
        );
    }

    #[test]
    fn long_file_name_centers_above_a_narrow_card_and_stays_inside_viewport() {
        let viewport = Viewport::new(500.0, 300.0).bounds();
        for (card_left, label_left) in [(200.0, 152.0), (-8.0, 0.0), (434.0, 340.0)] {
            let mut file = node("symbol_selection.rs", 0.0, 0.15);
            file.bounds = CanvasRect::new(CanvasPoint::new(card_left, 40.0), 64.0, 32.0);
            let nodes = [file];
            let labels = resolve(&nodes, (viewport, px(16.0), true), |node| {
                (node.label().to_owned(), px(144.0))
            });
            let Label { title, bounds, .. } = labels.first().expect("full name above narrow card");
            assert_eq!(title, "symbol_selection.rs");
            assert_eq!(
                *bounds,
                CanvasRect::new(CanvasPoint::new(label_left, 16.0), 160.0, 24.0)
            );
        }

        let nodes = [node("symbol_selection.rs", 0.0, 0.15)];
        assert!(
            resolve(
                &nodes,
                (Viewport::new(150.0, 300.0).bounds(), px(16.0), true),
                |_| ((), px(144.0))
            )
            .is_empty()
        );
    }

    #[test]
    fn file_name_switches_rows_at_the_card_edge_and_never_crosses_viewport() {
        let viewport = Viewport::new(160.0, 100.0).bounds();
        for (top, width, height, expected) in [
            (30.0, 160.0, 26.0, Some(CanvasPoint::new(1.0, 31.0))),
            (30.0, 160.0, 25.0, Some(CanvasPoint::new(40.0, 6.0))),
            (20.0, 64.0, 25.0, None),
            (80.0, 160.0, 26.0, None),
        ] {
            let mut file = node("main.rs", 0.0, 1.0);
            file.bounds = CanvasRect::new(CanvasPoint::new(0.0, top), width, height);
            let nodes = [file];
            let labels = resolve(&nodes, (viewport, px(16.0), true), |_| ((), px(64.0)));
            assert_eq!(labels.first().map(|label| label.bounds.origin()), expected);
        }

        let mut file = node("symbol_selection.rs", 0.0, 0.15);
        file.bounds = CanvasRect::new(CanvasPoint::new(50.0, 40.0), 64.0, 32.0);
        let nodes = [file];
        let labels = resolve(&nodes, (viewport, px(16.0), true), |_| ((), px(144.0)));
        assert_eq!(
            labels.first().map(|label| label.bounds),
            Some(CanvasRect::new(CanvasPoint::new(0.0, 16.0), 160.0, 24.0))
        );
    }

    #[test]
    fn hidden_file_names_keep_folder_label_geometry() {
        let nodes = [node("main.rs", 50.0, 0.65), node("app/src", 50.0, 0.65)];
        let labels = resolve(
            &nodes,
            (Viewport::new(500.0, 300.0).bounds(), px(16.0), false),
            |node| {
                assert!(matches!(node.id(), NodeId::Folder(_)));
                ((), px(64.0))
            },
        );

        let [label] = labels.as_slice() else {
            panic!("подпись папки должна остаться");
        };
        assert!(matches!(label.node.id(), NodeId::Folder(_)));
        assert_eq!(
            label.bounds,
            CanvasRect::new(CanvasPoint::new(33.15, 16.0), 96.0, 24.0)
        );
    }

    #[test]
    fn file_name_fades_with_screen_width_but_selection_keeps_it_readable() {
        let viewport = Viewport::new(500.0, 300.0).bounds();
        let opacity = |width, selected| {
            let mut file = node("symbol_selection.rs", 0.0, 0.15);
            file.bounds = CanvasRect::new(CanvasPoint::new(200.0, 40.0), width, 32.0);
            file.selected = selected;
            resolve(&[file], (viewport, px(16.0), true), |_| ((), px(144.0)))
                .first()
                .map(|label| label.opacity)
        };
        assert_eq!(opacity(8.0, true), None);
        assert!(opacity(16.0, false).is_some_and(|alpha| 0.0 < alpha && alpha < 0.5));
        assert!(opacity(32.0, false).is_some_and(|alpha| 0.5 < alpha && alpha < 1.0));
        assert_eq!(opacity(24.0, true), Some(1.0));
        assert_eq!(opacity(80.0, false), Some(1.0));
    }
}
