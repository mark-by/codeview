use std::ops::Range;

use codeview_canvas::{BlockPressed, CanvasMode, CanvasTool, CodeRow, NodeDetail, SourceLine};
use codeview_graph::NodeId;
use codeview_lsp::QueryKind;
use codeview_model::{FileId, SourceLocation};
use gpui_kit::component::{ActiveTheme, StyledExt as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::{
    AnyElement, App, Context, Div, Hsla, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, ParentElement, Role, SharedString, Stateful,
    StatefulInteractiveElement, Styled, WeakEntity, div, px,
};

use super::{
    shell::CodeView,
    symbol_targets::{LineToken, SymbolTarget, line_start_offsets, line_tokens},
};

impl CodeView {
    pub(super) fn select_block(&mut self, event: &BlockPressed, cx: &mut Context<'_, Self>) {
        let file = event.file();
        let Some(document) = self.documents.get(file) else {
            return;
        };
        let Some(card) = self.canvas.read(cx).code_card(file) else {
            return;
        };
        let source = card.source();
        if let Some(block) = source.declaration(event.offset())
            && let Some(target) = SymbolTarget::declaration((file, document), source, block)
        {
            self.select_symbol((target, event.additive()), cx);
        }
    }

    pub(super) fn render_map_symbol_targets(&self, cx: &Context<'_, Self>) -> Vec<AnyElement> {
        let canvas = self.canvas.read(cx);
        if canvas.mode() != CanvasMode::TreeMap {
            return Vec::new();
        }
        let Some(snapshot) = canvas.snapshot().cloned() else {
            return Vec::new();
        };
        snapshot
            .nodes()
            .iter()
            .filter_map(|node| {
                let NodeId::File(file) = node.id() else {
                    return None;
                };
                if node.detail() != NodeDetail::Code {
                    return None;
                }
                let source = node.source()?;
                let document = self.documents.get(file)?;
                let offsets = line_start_offsets(document);
                Some(render_node_targets(
                    node,
                    (file, source.lines(), &offsets),
                    cx,
                ))
            })
            .collect()
    }

    pub(super) fn render_map_answers(&self, cx: &App) -> Vec<AnyElement> {
        let Some(snapshot) = self.canvas.read(cx).snapshot().cloned() else {
            return Vec::new();
        };
        self.symbols
            .state()
            .overlay()
            .navigation_targets()
            .filter_map(|target| {
                let SourceLocation::Workspace(location) = target.location().location() else {
                    return None;
                };
                let node = snapshot.nodes().iter().find(
                    |node| matches!(node.id(), NodeId::File(file) if file == location.file()),
                )?;
                let bounds = node.bounds();
                let color = answer_color(target.kind(), cx);
                let id = format!(
                    "answer:{}:{}:{}",
                    target.query_id().as_uuid(),
                    location.file().path().as_str(),
                    location.range().start().get()
                );
                Some(
                    div()
                        .id(SharedString::from(id))
                        .absolute()
                        .left(px(bounds.origin().x()))
                        .top(px(bounds.origin().y()))
                        .w(px(bounds.width().max(1.0)))
                        .h(px(bounds.height().max(1.0)))
                        .rounded(cx.theme().radius)
                        .border_2()
                        .border_color(color)
                        .into_any_element(),
                )
            })
            .collect()
    }
}

pub(super) fn graph_symbol_targets(
    owner: &WeakEntity<CodeView>,
    (file, row): (&FileId, CodeRow<'_>),
    cx: &App,
) -> Vec<(Range<usize>, AnyElement)> {
    let Some(owner_entity) = owner.upgrade() else {
        return Vec::new();
    };
    let view = owner_entity.read(cx);
    let Some(document) = view.documents.get(file) else {
        return Vec::new();
    };
    let Some(line_offset) = row.line_offset() else {
        return Vec::new();
    };
    let Some(line) = document.get(line_offset..) else {
        return Vec::new();
    };
    let fragment = row.fragment_offset();
    let byte_len = row
        .source()
        .spans()
        .iter()
        .map(|span| span.text().len())
        .sum();
    let Some(end) = fragment.checked_add(byte_len) else {
        return Vec::new();
    };
    let visible = fragment..end;
    let Some(text) = line.get(visible.clone()) else {
        return Vec::new();
    };
    view.symbol_anchors.measure(file, (&row, text));
    if view.canvas.read(cx).state().tool() != CanvasTool::Select {
        return Vec::new();
    }
    let Some(base) = line_offset.checked_add(fragment) else {
        return Vec::new();
    };
    line_tokens(file, row.source(), (text, base))
        .into_iter()
        .filter_map(|token| {
            let target = token.target?;
            let start = usize::try_from(target.offset().get())
                .ok()?
                .checked_sub(base)?;
            let range = start..start.checked_add(token.text.len())?;
            if cut_identifier(line, &visible, &range) {
                return None;
            }
            let target = row
                .excerpt()
                .declaration(target.offset())
                .and_then(|block| SymbolTarget::declaration((file, document), row.excerpt(), block))
                .unwrap_or(target);
            let selected = view
                .symbols
                .state()
                .selection()
                .symbols()
                .iter()
                .any(|s| s.id().file() == file && s.offset() == target.offset());
            let mut element = symbol_target(target, owner, cx).size_full();
            if selected {
                element = element.bg(cx.theme().foreground.opacity(0.52));
            }
            let element = element.into_any_element();
            Some((range, element))
        })
        .collect()
}

fn cut_identifier(line: &str, visible: &Range<usize>, range: &Range<usize>) -> bool {
    let identifier = |ch: char| ch.is_alphanumeric() || ch == '_';
    (range.start == 0
        && line
            .get(..visible.start)
            .and_then(|s| s.chars().next_back())
            .is_some_and(identifier))
        || (range.end == visible.len()
            && line
                .get(visible.end..)
                .and_then(|s| s.chars().next())
                .is_some_and(identifier))
}

fn render_node_targets(
    node: &codeview_canvas::RenderNode,
    (file, lines, offsets): (&FileId, &[SourceLine], &[usize]),
    cx: &Context<'_, CodeView>,
) -> AnyElement {
    let bounds = node.bounds();
    div()
        .absolute()
        .left(px(bounds.origin().x()))
        .top(px(bounds.origin().y()))
        .w(px(bounds.width().max(1.0)))
        .h(px(bounds.height().max(1.0)))
        .overflow_hidden()
        .border_1()
        .border_color(cx.theme().border.opacity(0.0))
        .v_flex()
        .child(div().h_6().flex_none())
        .child(
            v_flex()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .p_2()
                .gap_0p5()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(cx.theme().mono_font_size)
                .text_color(cx.theme().foreground.opacity(0.0))
                .children(lines.iter().take(8).enumerate().map(|(line_ix, line)| {
                    let text = line
                        .spans()
                        .iter()
                        .map(codeview_canvas::SourceSpan::text)
                        .collect::<String>();
                    let offset = offsets.get(line_ix).copied().unwrap_or_default();
                    let tokens = line_tokens(file, line, (&text, offset));
                    h_flex()
                        .h_4()
                        .flex_none()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .children(tokens.into_iter().map(|token| render_token(token, cx)))
                        .into_any_element()
                })),
        )
        .into_any_element()
}

fn render_token(token: LineToken, cx: &Context<'_, CodeView>) -> AnyElement {
    let Some(target) = token.target else {
        return div().flex_none().child(token.text).into_any_element();
    };
    symbol_target(target, &cx.entity().downgrade(), cx)
        .child(token.text)
        .into_any_element()
}

fn symbol_target(
    target: super::symbol_targets::SymbolTarget,
    owner: &WeakEntity<CodeView>,
    cx: &App,
) -> Stateful<Div> {
    let id = SharedString::from(format!(
        "symbol-target:{}:{}:{}",
        target.id().file().root().as_uuid(),
        target.id().file().path().as_str(),
        target.offset().get()
    ));
    let click_target = target.clone();
    let hover_name = target.name().to_owned();
    let key_target = target;
    let click_owner = owner.clone();
    let key_owner = owner.clone();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(format!("Select symbol {hover_name}"))
        .focusable()
        .tab_stop(true)
        .flex_none()
        .hover(|style| style.bg(cx.theme().selection.opacity(0.25)))
        .focus_visible(|style| style.bg(cx.theme().selection.opacity(0.4)))
        .tooltip(move |window, cx| Tooltip::new(hover_name.clone()).build(window, cx))
        .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
            // GPUI переносит фокус следующим обработчиком и отменяет выбор фона.
            if click_owner
                .update(cx, |view, cx| {
                    view.select_symbol((click_target.clone(), event.modifiers.shift), cx);
                })
                .is_err()
            {
                tracing::debug!("владелец выбора символов завершил работу");
            }
        })
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            if event.keystroke.key == "enter"
                && key_owner
                    .update(cx, |view, cx| {
                        view.select_symbol(
                            (key_target.clone(), event.keystroke.modifiers.shift),
                            cx,
                        );
                    })
                    .is_ok()
            {
                cx.stop_propagation();
            }
        })
}

pub(super) fn answer_color(kind: QueryKind, cx: &App) -> Hsla {
    match kind {
        QueryKind::Definition => cx.theme().primary,
        QueryKind::References | QueryKind::Callers => cx.theme().info,
        QueryKind::Implementation | QueryKind::TypeDefinition => cx.theme().success,
        QueryKind::Callees => cx.theme().warning,
        QueryKind::Ancestors | QueryKind::Descendants => cx.theme().muted_foreground,
        _ => {
            tracing::warn!("unknown answer kind");
            cx.theme().border
        }
    }
}
