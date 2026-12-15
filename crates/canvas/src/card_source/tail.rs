use std::sync::Arc;

use gpui_kit::{
    component::{
        ActiveTheme, Sizable as _,
        input::{Textarea, TextareaState},
        tooltip::Tooltip,
    },
    *,
};

use crate::SourceExcerpt;

/// Состояние только видимой длинной строки; не входит в граф или раскладку.
pub(super) struct Tail {
    focus: FocusHandle,
    page: usize,
    reader: Option<Entity<TextareaState>>,
}

impl Tail {
    pub(super) fn new(page: usize, cx: &App) -> Self {
        Self {
            focus: cx.focus_handle(),
            page,
            reader: None,
        }
    }

    pub(super) fn page(&self, count: usize) -> usize {
        self.page.min(count - 1)
    }

    pub(super) fn reader(&self, height: Pixels) -> Option<AnyElement> {
        self.reader.as_ref().map(|state| {
            Textarea::new(state)
                .readonly(true)
                .xsmall()
                .bordered(false)
                .text_size(height * 0.62)
                .line_height(height * 0.75)
                .h(height)
                .aria_label("Full source line")
                .into_any_element()
        })
    }
}

pub(super) struct LineParts {
    source: Arc<SourceExcerpt>,
    line: usize,
    count: usize,
}

impl LineParts {
    pub(super) const fn new(source: Arc<SourceExcerpt>, line: usize, count: usize) -> Self {
        Self {
            source,
            line,
            count,
        }
    }

    pub(super) fn key(&self, page: Option<usize>) -> ElementId {
        // Новая ревизия документа не должна унаследовать старое поле копирования.
        ElementId::named_usize(
            format!("tail-{}-{page:?}", self.line),
            Arc::as_ptr(&self.source) as usize,
        )
    }

    pub(super) fn control(self, state: Entity<Tail>, zoom: f32, cx: &App) -> AnyElement {
        let Self {
            source,
            line,
            count,
        } = self;
        let page = state.read(cx).page(count);
        let focus = state.clone();
        let toggle = state.clone();
        let open = state.read(cx).reader.is_some();
        let label = if open {
            "×".into()
        } else {
            format!("{}/{} ›", page + 1, count)
        };
        let help = "Next part · Shift-click: previous · Home/End: first/last · Enter: select and copy full line";
        div()
            .id(("line-parts", line))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().secondary)
            .text_color(cx.theme().foreground)
            .text_size(px(11.0 * zoom))
            .cursor_pointer()
            .track_focus(&state.read(cx).focus)
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(format!(
                "Line {}, part {} of {}. {help}",
                line + 1,
                page + 1,
                count
            ))
            .tooltip(move |window, cx| Tooltip::new(help).build(window, cx))
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                focus.update(cx, |tail, cx| {
                    tail.focus.focus(window, cx);
                    if tail.reader.take().is_none() {
                        tail.page = if event.modifiers.shift {
                            (page + count - 1) % count
                        } else {
                            (page + 1) % count
                        };
                    }
                    cx.notify();
                });
                cx.stop_propagation();
            })
            .on_key_down(move |event, window, cx| {
                let key = event.keystroke.key.as_str();
                toggle.update(cx, |tail, cx| {
                    tail.page = match key {
                        "home" => 0,
                        "end" => count - 1,
                        "left" => page.saturating_sub(1),
                        "right" | "space" => (page + 1).min(count - 1),
                        "enter" => {
                            let Some(full) = source.lines().get(line) else {
                                return;
                            };
                            let text: String = full.spans().iter().map(|s| s.text()).collect();
                            // Однострочный Input удаляет табуляцию при нормализации.
                            let input = cx.new(|cx| {
                                TextareaState::new(window, cx)
                                    .soft_wrap(false)
                                    .default_value(text)
                            });
                            input.focus_handle(cx).focus(window, cx);
                            tail.reader = Some(input);
                            page
                        }
                        _ => return,
                    };
                    cx.stop_propagation();
                    cx.notify();
                });
            })
            .child(label)
            .into_any_element()
    }
}
