use codeview_graph::NodeId;
use gpui_kit::component::{ActiveTheme, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, Stateful,
    Styled, div, px, rems,
};

use crate::canvas::card_source::CodeTargets;
use crate::{CanvasRect, NodeDetail, RenderNode};

pub(super) const HEADER_REMS: f32 = 1.5;
const LABEL_REMS: f32 = 0.875;
const LABEL_INSET_REMS: f32 = 0.5;
const ICON_REMS: f32 = 0.75;
const ICON_GAP_REMS: f32 = 0.25;
const SOLID_FILE_SIDE: Pixels = px(12.0);
pub(super) const SOURCE_GLYPH_THRESHOLD: Pixels = px(7.0);

#[derive(Debug, PartialEq, Eq)]
enum FileLod {
    Solid,
    Strips,
    Text,
}

pub(super) fn solid(bounds: CanvasRect) -> bool {
    px(bounds.width().min(bounds.height())) < SOLID_FILE_SIDE
}

fn file_lod(bounds: CanvasRect, font_size: Pixels) -> FileLod {
    // У длинного файла шрифт уже нечитаем, но цветные полосы ещё различимы.
    // Только экранный размер карточки определяет переход к сплошной заливке.
    if solid(bounds) {
        FileLod::Solid
    } else if font_size < SOURCE_GLYPH_THRESHOLD {
        FileLod::Strips
    } else {
        FileLod::Text
    }
}

fn is_overview(graph_zoom: Option<f32>, font_size: Pixels) -> bool {
    graph_zoom.is_some_and(|zoom| px(f32::from(font_size) * zoom) < SOURCE_GLYPH_THRESHOLD)
}

#[derive(Default)]
pub(super) struct NodeLayers<'a> {
    pub targets: Option<&'a CodeTargets>,
    pub highlight: Option<crate::canvas::navigation::Highlight>,
    pub diff_visible: bool,
    pub highlight_changes: bool,
    pub comparison: Option<crate::canvas::diff_paint::DiffPaint>,
    pub lens: Option<&'a crate::CanvasLens>,
}

pub(super) fn render_node(
    node: &RenderNode,
    layers: NodeLayers<'_>,
    cx: &App,
) -> impl IntoElement + 'static {
    let NodeLayers {
        targets,
        highlight,
        diff_visible,
        highlight_changes,
        comparison,
        lens,
    } = layers;
    let bounds = node.bounds();
    let file_colour = node.id().file().map(|file| {
        let silhouette = match node.graph_zoom {
            Some(_) => solid(bounds),
            None => node.detail() == NodeDetail::Block,
        };
        file_colour(file, lens.filter(|_| silhouette))
    });
    let (border, background) = node_colors(node, (file_colour, diff_visible), cx);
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
        .rounded(px(f32::from(cx.theme().radius) * zoom))
        .border(px(zoom.min(1.0)))
        .border_color(border)
        .bg(background)
        .text_color(cx.theme().foreground);
    if let Some(zoom) = node.graph_zoom {
        render_graph_contents(
            GraphContent {
                node,
                highlight,
                targets,
                zoom,
                file_colour,
                diff_visible,
                highlight_changes,
                comparison,
            },
            card,
            cx,
        )
    } else {
        card.flex()
            .flex_col()
            .when(node.detail() != NodeDetail::Block, |card| {
                card.child(render_label(
                    node,
                    (node.label().to_owned(), diff_visible),
                    cx,
                ))
            })
            .when_some(
                node.source.as_ref().map(std::sync::Arc::clone),
                |card, source| {
                    card.child(crate::canvas::card_source::render(
                        source,
                        (None, diff_visible, highlight_changes),
                        cx,
                    ))
                },
            )
    }
}

pub(super) fn file_colour(file: &codeview_model::FileId, lens: Option<&crate::CanvasLens>) -> Hsla {
    lens.and_then(|lens| lens.colour(file))
        .unwrap_or_else(|| crate::canvas::palette::file_colour(file.path().as_str()))
}

fn node_colors(
    node: &RenderNode,
    (file_colour, diff_visible): (Option<Hsla>, bool),
    cx: &App,
) -> (Hsla, Hsla) {
    let border = if node.is_selected() {
        cx.theme().selection
    } else {
        match node.id().try_file() {
            Ok(_) => file_colour.unwrap_or(cx.theme().border),
            Err(_) if diff_visible && node.is_dirty_folder() => cx.theme().success,
            Err(_) if is_overview(node.graph_zoom, cx.theme().mono_font_size) => {
                cx.theme().muted_foreground
            }
            Err(_) => cx.theme().border,
        }
    };
    let background = match (file_colour, node.graph_zoom, node.detail()) {
        (None, _, _) => cx.theme().secondary,
        (Some(colour), None, NodeDetail::Block) => colour,
        (Some(_), _, _) => cx.theme().popover,
    };
    (border, background)
}

struct GraphContent<'a> {
    node: &'a RenderNode,
    highlight: Option<crate::canvas::navigation::Highlight>,
    targets: Option<&'a CodeTargets>,
    zoom: f32,
    file_colour: Option<Hsla>,
    diff_visible: bool,
    highlight_changes: bool,
    comparison: Option<crate::canvas::diff_paint::DiffPaint>,
}

fn render_graph_contents(
    content: GraphContent<'_>,
    card: Stateful<Div>,
    cx: &App,
) -> Stateful<Div> {
    let GraphContent {
        node,
        highlight,
        targets,
        zoom,
        file_colour,
        diff_visible,
        highlight_changes,
        comparison,
    } = content;
    let NodeId::File(file) = node.id() else {
        return card;
    };
    let font_size = px(f32::from(cx.theme().mono_font_size) * zoom);
    let strips = match file_lod(node.bounds(), font_size) {
        FileLod::Solid => return card.bg(file_colour.unwrap_or(cx.theme().popover)),
        FileLod::Strips => true,
        FileLod::Text => false,
    };
    card.flex().flex_col().when_some(
        node.source.as_ref().map(std::sync::Arc::clone),
        |card, source| {
            let summary = (diff_visible && !strips)
                .then(|| change_summary(&source, cx))
                .flatten();
            let targets = targets
                .filter(|_| !strips)
                .map(|targets| (file.clone(), std::rc::Rc::clone(targets)));
            let folded = comparison
                .as_ref()
                .filter(|input| input.rows.is_folded())
                .map(|input| {
                    (
                        input.file.clone(),
                        std::sync::Arc::clone(&input.rows),
                        input.owner.clone(),
                    )
                });
            let graph = crate::canvas::card_source::GraphSource {
                world_width: node.bounds().width() / zoom,
                highlight,
                zoom,
                strips,
                targets,
                dependency_rows: node.dependency_rows.as_ref().map(std::sync::Arc::clone),
                folded,
            };
            let card = if let Some(mut input) = comparison.filter(|input| !input.rows.is_folded()) {
                input.strips = strips;
                card.child(crate::canvas::diff_paint::render(input, cx))
            } else {
                card.child(crate::canvas::card_source::render(
                    source,
                    (Some(graph), diff_visible, highlight_changes),
                    cx,
                ))
            };
            card.when_some(summary, |card, summary| {
                card.child(
                    div()
                        .absolute()
                        .top_0()
                        .right(rems(LABEL_INSET_REMS))
                        .child(summary),
                )
            })
        },
    )
}

pub(super) fn label_size(rem: Pixels) -> Pixels {
    px(f32::from(rem) * LABEL_REMS)
}

pub(super) fn label_width(node: &RenderNode, title: Pixels, rem: Pixels) -> Pixels {
    let icon = if matches!(node.id(), NodeId::Folder(_)) {
        ICON_REMS + ICON_GAP_REMS
    } else {
        0.0
    };
    let padding = LABEL_INSET_REMS.mul_add(2.0, icon);
    px(f32::from(rem).mul_add(padding, title.into()))
}

pub(super) fn render_label(
    node: &RenderNode,
    (title, diff_visible): (impl IntoElement + 'static, bool),
    cx: &App,
) -> impl IntoElement + 'static {
    let summary = node
        .source
        .as_ref()
        .filter(|_| diff_visible && node.graph_zoom.is_none())
        .and_then(|source| change_summary(source, cx));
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
            let title_colour = if diff_visible && node.is_dirty_folder() {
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
        .when_some(summary, |header, summary| {
            header.justify_between().child(summary)
        })
}

fn change_summary(source: &crate::SourceExcerpt, cx: &App) -> Option<Div> {
    let (added, removed) = source.change_counts();
    let new_file = source.is_new_file();
    (added > 0 || removed > 0 || new_file).then(|| {
        let theme = cx.theme();
        h_flex()
            .h(rems(HEADER_REMS))
            .flex_none()
            .gap(rems(LABEL_INSET_REMS))
            .text_size(rems(LABEL_REMS))
            .when(added > 0, |row| {
                row.child(div().text_color(theme.success).child(format!("+{added}")))
            })
            .when(removed > 0, |row| {
                row.child(div().text_color(theme.danger).child(format!("−{removed}")))
            })
            .when(new_file, |row| {
                row.child(div().text_color(theme.success).child("New"))
            })
    })
}

fn node_element_id(id: &NodeId) -> ElementId {
    let kind = match id.try_file() {
        Ok(_) => "file",
        Err(_) => "folder",
    };
    let root = id.root();
    let path = id.path().as_str();
    ElementId::Name(format!("canvas-{kind}-{}-{path}", root.as_uuid()).into())
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::{FileLod, file_lod, is_overview};
    use crate::{Camera, CanvasPoint, CanvasRect};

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

    #[test]
    fn overview_uses_the_existing_glyph_lod_threshold() {
        assert!(is_overview(Some(0.49), px(14.0)));
        assert!(!is_overview(Some(0.5), px(14.0)));
        assert!(!is_overview(None, px(14.0)));
    }
}
