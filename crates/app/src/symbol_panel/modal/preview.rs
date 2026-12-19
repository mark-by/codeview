use codeview_canvas::{CanvasView, SourceExcerpt, SourceLine, code_paper};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{
    App, Div, HighlightStyle, ParentElement as _, Rems, Styled as _, StyledText, Window, div, rems,
};

use super::locations::Row;

const ROW_REMS: f32 = 6.75;

pub(super) fn list_height(count: usize) -> Rems {
    let rows = u8::try_from(count.min(5)).unwrap_or_default();
    rems(if rows == 0 {
        4.
    } else {
        (f32::from(rows) * ROW_REMS).min(30.)
    })
}

pub(super) fn row(
    (row, canvas): (&Row, &CanvasView),
    (selected, activate): (bool, impl Fn(&mut Window, &mut App) + 'static),
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let snippet = row
        .location
        .workspace()
        .ok()
        .and_then(|location| {
            if row.base {
                canvas.base_source_excerpt(location.file())
            } else {
                canvas.source_excerpt(location.file())
            }
        })
        .zip(row.target);
    let content = v_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .min_w_0()
                .text_xs()
                .child(div().flex_shrink_0().font_semibold().child(row.kind))
                .child(
                    div()
                        .truncate()
                        .text_color(theme.muted_foreground)
                        .child(row.path.clone()),
                ),
        )
        .child(if let Some((source, target)) = snippet {
            preview(source, target, cx)
        } else {
            let reason = if row.location.workspace().is_err() {
                "Outside the open workspace"
            } else {
                "Source unavailable"
            };
            div()
                .h(rems(3.75))
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(reason)
        });
    let label = format!("{} · {}", row.kind, row.path);
    div().h(rems(ROW_REMS)).w_full().pr_2().pb_2().child(
        Button::new(row.id.clone())
            .ghost()
            .small()
            .size_full()
            .tab_index(-1)
            .selected(selected)
            .aria_selected(selected)
            .disabled(snippet.is_none())
            .accessibility_label(label)
            .child(content)
            .on_click(move |_, window, cx| activate(window, cx)),
    )
}

fn preview(source: &SourceExcerpt, target: usize, cx: &App) -> Div {
    let rows = [target.checked_sub(1), Some(target), target.checked_add(1)];
    let lines = rows.map(|index| index.and_then(|i| source.lines().get(i)));
    let indent = lines
        .iter()
        .flatten()
        .filter_map(|line| line.text().find(|c: char| !c.is_whitespace()))
        .min()
        .unwrap_or_default();
    v_flex()
        .h(rems(3.75))
        .min_w_0()
        .overflow_hidden()
        .rounded(cx.theme().radius)
        .bg(code_paper())
        .font_family(cx.theme().mono_font_family.clone())
        .text_xs()
        .children(
            rows.into_iter()
                .zip(lines)
                .map(|row| preview_line(row, (target, indent), cx)),
        )
}

fn preview_line(
    (index, source): (Option<usize>, Option<&SourceLine>),
    (target, indent): (usize, usize),
    cx: &App,
) -> Div {
    let mut line = h_flex()
        .h(rems(1.25))
        .w_full()
        .min_w_0()
        .gap_2()
        .px_2()
        .overflow_hidden()
        .whitespace_nowrap();
    if let (Some(index), Some(source)) = (index, source) {
        if index == target {
            line = line.bg(cx.theme().info.opacity(0.24));
        }
        line = line
            .child(
                div()
                    .w(rems(3.5))
                    .flex_shrink_0()
                    .text_right()
                    .text_color(cx.theme().muted_foreground)
                    .child(index.saturating_add(1).to_string()),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .child(styled_source(source, indent)),
            );
    }
    line
}

fn styled_source(line: &SourceLine, mut indent: usize) -> StyledText {
    // В предпросмотр не попадает хвост длинной строки за шириной модального окна.
    const PREVIEW_BYTES: usize = 512;
    let mut text = String::new();
    let mut highlights = Vec::new();
    let mut rest = PREVIEW_BYTES;
    for span in line.spans() {
        let start = text.len();
        let token = span.text();
        let skipped = token.ceil_char_boundary(indent);
        indent = indent.saturating_sub(skipped);
        let Some(token) = token.get(skipped..).filter(|token| !token.is_empty()) else {
            continue;
        };
        let end = token.floor_char_boundary(rest);
        for ch in token.get(..end).unwrap_or_default().chars() {
            if ch == '\t' {
                text.push_str("    ");
            } else {
                text.push(ch);
            }
        }
        if text.len() != start {
            highlights.push((
                start..text.len(),
                HighlightStyle {
                    color: Some(span.ink()),
                    ..HighlightStyle::default()
                },
            ));
        }
        if end < token.len() {
            text.push('…');
            break;
        }
        rest = rest.saturating_sub(end);
    }
    StyledText::new(text).with_highlights(highlights)
}
