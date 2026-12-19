use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
    sync::Arc,
};

use codeview_canvas::{
    BlockPressed, CanvasMode, CanvasTool, CodeRow, CodeSide, NodeDetail, SourceLine,
};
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
    symbol_targets::{FragmentTargets, LineToken, SymbolTarget, line_start_offsets, line_tokens},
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
        if source.document() != Some(document) {
            return;
        }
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

type TargetElements = Vec<(Range<usize>, AnyElement)>;

#[cfg(test)]
mod tests;

pub(super) fn graph_symbol_targets(
    owner: WeakEntity<CodeView>,
) -> impl Fn(&FileId, CodeRow<'_>, &App) -> TargetElements {
    let frame = Cell::new(None);
    let lines = RefCell::new(Default::default());
    move |file, row, cx| {
        let current = Some(row.target_frame());
        let mut lines = lines.borrow_mut();
        if frame.replace(current) != current {
            *lines = Default::default();
        }
        render_graph_targets((&owner, &mut lines), (file, row), cx)
    }
}

#[derive(Default)]
struct LineTargets {
    line: Option<(FileId, usize)>,
    fragments: FragmentTargets<TargetPresentation>,
}

impl LineTargets {
    fn for_line(
        &mut self,
        file: &FileId,
        offset: usize,
    ) -> &mut FragmentTargets<TargetPresentation> {
        if !matches!(&self.line, Some((id, start)) if id == file && *start == offset) {
            self.line = Some((file.clone(), offset));
            self.fragments = FragmentTargets::default();
        }
        &mut self.fragments
    }
}

fn render_graph_targets(
    (owner, lines): (&WeakEntity<CodeView>, &mut [LineTargets; 2]),
    (file, row): (&FileId, CodeRow<'_>),
    cx: &App,
) -> TargetElements {
    let Some(owner_entity) = owner.upgrade() else {
        return Vec::new();
    };
    let view = owner_entity.read(cx);
    let excerpt = row.excerpt();
    let (Some(document), Some(line), Some(line_offset)) = (
        excerpt.document(),
        excerpt.lines().get(row.index()),
        row.line_offset(),
    ) else {
        return Vec::new();
    };
    let fragment = row.fragment_offset();
    let byte_len = row.source().text().len();
    let Some(end) = fragment.checked_add(byte_len) else {
        return Vec::new();
    };
    let visible = fragment..end;
    if line.text().get(visible.clone()) != Some(row.source().text()) {
        return Vec::new();
    }
    view.symbol_anchors.measure(file, &row);
    if view.canvas.read(cx).state().tool() != CanvasTool::Select {
        return Vec::new();
    }
    let active = match row.side() {
        CodeSide::Current => &mut lines[0],
        CodeSide::Base => &mut lines[1],
        _ => return Vec::new(),
    };
    active
        .for_line(file, line_offset)
        .visible((file, line, line_offset, visible), |target| {
            let target = excerpt
                .declaration(target.offset())
                .and_then(|block| SymbolTarget::declaration((file, document), excerpt, block))
                .unwrap_or(target)
                .on_side(row.side())?;
            let selected = view
                .symbols
                .state()
                .selection()
                .symbols()
                .iter()
                .any(|s| s.offset() == target.offset() && s.id() == target.id());
            Some(TargetPresentation::new(target, selected))
        })
        .into_iter()
        .map(|hit| {
            let selected = hit.target.selected;
            let mut element =
                symbol_target((hit.target, Some(document), hit.part), owner, cx).size_full();
            if selected {
                element = element.bg(cx.theme().foreground.opacity(0.52));
            }
            (hit.range, element.into_any_element())
        })
        .collect()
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
                    let text = line.text();
                    let offset = offsets.get(line_ix).copied().unwrap_or_default();
                    let tokens = line_tokens(file, line, (text, offset));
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
    let target = Rc::new(TargetPresentation::new(target, false));
    symbol_target((target, None, None), &cx.entity().downgrade(), cx)
        .child(token.text)
        .into_any_element()
}

struct TargetPresentation {
    target: SymbolTarget,
    label: SharedString,
    selected: bool,
}

impl TargetPresentation {
    fn new(target: SymbolTarget, selected: bool) -> Self {
        const LABEL_NAME_CHARS: usize = 96;
        let name = target.name();
        // GPUI копирует подпись в каждый узел AccessKit. Подсказка хранит полное имя.
        let (name, ellipsis) = name
            .char_indices()
            .nth(LABEL_NAME_CHARS)
            .and_then(|(end, _)| name.get(..end))
            .map_or((name, ""), |prefix| (prefix, "…"));
        let label = format!("Select symbol {name}{ellipsis}");
        Self {
            target,
            label: label.into(),
            selected,
        }
    }
}

fn symbol_target(
    (presentation, document, part): (Rc<TargetPresentation>, Option<&Arc<str>>, Option<usize>),
    owner: &WeakEntity<CodeView>,
    cx: &App,
) -> Stateful<Div> {
    let target = &presentation.target;
    let mut id = format!(
        "symbol-target:{}:{}:{}",
        target.id().file().root().as_uuid(),
        target.id().file().path().as_str(),
        target.offset().get()
    );
    if target.side() == CodeSide::Base {
        id.push_str(":base");
    }
    if let Some(part) = part {
        id.push(':');
        id.push_str(&part.to_string());
    }
    let id = SharedString::from(id);
    let click_document = document.cloned();
    let key_document = click_document.clone();
    let click = Rc::clone(&presentation);
    let hover = Rc::clone(&presentation);
    let label = presentation.label.clone();
    let click_owner = owner.clone();
    let key_owner = owner.clone();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .focusable()
        .tab_stop(true)
        .flex_none()
        .hover(|style| style.bg(cx.theme().selection.opacity(0.25)))
        .focus_visible(|style| style.bg(cx.theme().selection.opacity(0.4)))
        .tooltip(move |window, cx| Tooltip::new(hover.target.name().to_owned()).build(window, cx))
        .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
            // GPUI переносит фокус следующим обработчиком и отменяет выбор фона.
            if click_owner
                .update(cx, |view, cx| {
                    if same_document(view, (&click.target, click_document.as_ref()), cx) {
                        view.select_symbol((click.target.clone(), event.modifiers.shift), cx);
                    }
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
                        if same_document(view, (&presentation.target, key_document.as_ref()), cx) {
                            view.select_symbol(
                                (presentation.target.clone(), event.keystroke.modifiers.shift),
                                cx,
                            );
                        }
                    })
                    .is_ok()
            {
                cx.stop_propagation();
            }
        })
}

fn same_document(
    view: &CodeView,
    (target, source): (&SymbolTarget, Option<&Arc<str>>),
    cx: &App,
) -> bool {
    let Some(source) = source else { return true };
    let file = target.id().file();
    let current = match target.side() {
        CodeSide::Current => view.documents.get(file).map(AsRef::as_ref),
        CodeSide::Base => view
            .canvas
            .read(cx)
            .base_source_excerpt(file)
            .and_then(|excerpt| excerpt.document())
            .map(AsRef::as_ref),
        _ => return false,
    };
    current == Some(source.as_ref())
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
