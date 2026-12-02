use gpui_kit::component::{ActiveTheme, Sizable as _, h_flex, v_flex};
use gpui_kit::{prelude::FluentBuilder as _, *};

use crate::{CanvasRect, NodeDetail, RenderNode, card_source::CodeTargets, source::code_paper};
use codeview_graph::NodeId;

pub(super) const HEADER_REMS: f32 = 1.5;
const LABEL_REMS: f32 = 0.875;
const LABEL_INSET_REMS: f32 = 0.5;
const ICON_REMS: f32 = 0.75;
const ICON_GAP_REMS: f32 = 0.25;
const SOLID_FILE_SIDE: Pixels = px(12.0);
const SOURCE_GLYPH_THRESHOLD: Pixels = px(7.0);

#[derive(Debug, PartialEq, Eq)]
enum FileLod {
    Solid,
    Strips,
    Text,
}

fn file_lod(bounds: CanvasRect, font_size: Pixels) -> FileLod {
    // У длинного файла шрифт уже нечитаем, но цветные полосы ещё различимы.
    // Только экранный размер карточки определяет переход к сплошной заливке.
    if px(bounds.width().min(bounds.height())) < SOLID_FILE_SIDE {
        FileLod::Solid
    } else if font_size < SOURCE_GLYPH_THRESHOLD {
        FileLod::Strips
    } else {
        FileLod::Text
    }
}

pub(crate) fn render_node(
    node: &RenderNode,
    targets: Option<&CodeTargets>,
    cx: &App,
) -> impl IntoElement + 'static {
    let bounds = node.bounds();
    let selected = node.is_selected();
    let file_colour = match node.id() {
        NodeId::File(file) => Some(crate::palette::file_colour(file.path().as_str())),
        NodeId::Folder(_) => None,
    };
    let border = if selected {
        cx.theme().selection
    } else {
        file_colour.unwrap_or_else(|| {
            if node.is_dirty_folder() {
                cx.theme().success
            } else {
                cx.theme().border
            }
        })
    };
    let background = match node.id() {
        NodeId::File(_) if node.graph_zoom.is_none() && node.detail() == NodeDetail::Block => {
            file_colour.unwrap_or(cx.theme().popover)
        }
        NodeId::File(_) => cx.theme().popover,
        NodeId::Folder(_) => cx.theme().secondary,
    };
    let zoom = node.graph_zoom.unwrap_or(1.0);
    let card = div()
        .id(node_element_id(node.id()))
        .absolute()
        .left(px(bounds.origin().x()))
        .top(px(bounds.origin().y()))
        .w(px(if node.graph_zoom.is_some() {
            bounds.width()
        } else {
            bounds.width().max(1.0)
        }))
        .h(px(if node.graph_zoom.is_some() {
            bounds.height()
        } else {
            bounds.height().max(1.0)
        }))
        .overflow_hidden()
        .rounded(cx.theme().radius * zoom)
        .border(px(zoom.min(1.0)))
        .border_color(border)
        .bg(background)
        .text_color(cx.theme().foreground);
    if let Some(zoom) = node.graph_zoom {
        match node.id() {
            NodeId::File(file) => {
                let strips = match file_lod(bounds, cx.theme().mono_font_size * zoom) {
                    FileLod::Solid => {
                        return card.bg(file_colour.unwrap_or(cx.theme().popover));
                    }
                    FileLod::Strips => true,
                    FileLod::Text => false,
                };
                card.flex()
                    .flex_col()
                    .child(div().h(rems(HEADER_REMS * zoom)).flex_none())
                    .when_some(
                        node.source.as_ref().map(std::sync::Arc::clone),
                        |card, source| {
                            let targets = targets
                                .filter(|_| !strips)
                                .map(|targets| (file.clone(), targets.clone()));
                            card.child(crate::card_source::render(
                                source, zoom, strips, targets, cx,
                            ))
                        },
                    )
            }
            NodeId::Folder(_) => card,
        }
    } else {
        card.when(node.detail() != NodeDetail::Block, |card| {
            card.child(render_label(node, node.label().to_owned().into(), cx))
        })
        .when_some(node.source(), |card, source| {
            card.child(render_map_source(source, cx))
        })
    }
}

pub(super) fn label_size(rem: Pixels) -> Pixels {
    rem * LABEL_REMS
}

pub(super) fn label_width(node: &RenderNode, title: Pixels, rem: Pixels) -> Pixels {
    let icon = if matches!(node.id(), NodeId::Folder(_)) {
        ICON_REMS + ICON_GAP_REMS
    } else {
        0.0
    };
    title + rem * (2.0 * LABEL_INSET_REMS + icon)
}

pub(super) fn render_label(
    node: &RenderNode,
    title: SharedString,
    cx: &App,
) -> impl IntoElement + 'static {
    h_flex()
        .w_full()
        .h(rems(HEADER_REMS))
        .flex_none()
        .px(rems(LABEL_INSET_REMS))
        .gap(rems(ICON_GAP_REMS))
        .overflow_hidden()
        .border_b_1()
        .border_color(cx.theme().border)
        .text_size(rems(LABEL_REMS))
        .line_height(rems(1.25))
        .when(matches!(node.id(), NodeId::Folder(_)), |element| {
            let title_colour = if node.is_dirty_folder() {
                cx.theme().success
            } else {
                cx.theme().muted_foreground
            };
            let icon = if node.is_collapsed() {
                gpui_kit::assets::IconName::ChevronRight
            } else {
                gpui_kit::assets::IconName::ChevronDown
            };
            element.text_color(title_colour).child(
                gpui_kit::component::Icon::new(icon)
                    .xsmall()
                    .size(rems(ICON_REMS)),
            )
        })
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .child(title),
        )
}

fn render_map_source(source: &crate::SourceExcerpt, cx: &App) -> impl IntoElement + 'static {
    v_flex()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .p_2()
        .gap_0p5()
        .bg(code_paper())
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(cx.theme().mono_font_size)
        .children(source.lines().iter().take(8).map(|line| {
            h_flex()
                .h_4()
                .flex_none()
                .overflow_hidden()
                .whitespace_nowrap()
                .children(line.spans().iter().map(|span| {
                    div()
                        .flex_none()
                        .text_color(span.class().ink())
                        .child(span.text().to_owned())
                }))
        }))
}

fn node_element_id(id: &NodeId) -> ElementId {
    let (kind, root, path) = match id {
        NodeId::File(file) => ("file", file.root(), file.path().as_str()),
        NodeId::Folder(folder) => ("folder", folder.root(), folder.path().as_str()),
    };
    ElementId::Name(format!("canvas-{kind}-{}-{path}", root.as_uuid()).into())
}

#[cfg(test)]
mod tests {
    use super::{FileLod, file_lod};
    use crate::{Camera, CanvasPoint, CanvasRect};
    use gpui_kit::px;

    fn projected(width: f32, height: f32, zoom: f32) -> CanvasRect {
        let mut camera = Camera::default();
        assert!(camera.zoom_by(zoom));
        CanvasRect::new(CanvasPoint::new(0.0, 0.0), width, height).to_screen(&camera)
    }

    #[test]
    fn graph_file_goes_from_text_to_strips_to_solid() {
        assert_eq!(
            file_lod(projected(1200.0, 8000.0, 0.1), px(1.4)),
            FileLod::Strips
        );
        assert_eq!(
            file_lod(projected(1200.0, 8000.0, 0.16), px(2.24)),
            FileLod::Strips
        );
        for (zoom, expected) in [
            (1.0, FileLod::Text),
            (0.25, FileLod::Strips),
            (0.05, FileLod::Solid),
        ] {
            assert_eq!(
                file_lod(projected(240.0, 160.0, zoom), px(14.0 * zoom)),
                expected
            );
        }
        assert_eq!(
            file_lod(projected(1200.0, 24.0, 0.5), px(7.0)),
            FileLod::Text
        );
        assert_eq!(
            file_lod(projected(1200.0, 24.0, 0.49), px(7.0)),
            FileLod::Solid
        );
    }
}
