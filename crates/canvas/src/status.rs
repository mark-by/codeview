use gpui_kit::component::{ActiveTheme, StyledExt as _, spinner::Spinner, v_flex};
use gpui_kit::{
    Context, IntoElement, ParentElement, SharedString, Styled, div, prelude::FluentBuilder as _,
};

use crate::{CanvasStatus, CanvasView};

impl CanvasView {
    pub(super) fn render_status(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let (title, detail): (SharedString, SharedString) = match self.status() {
            CanvasStatus::Empty => (
                "No local folder is open".into(),
                "The canvas will appear after a local workspace is loaded.".into(),
            ),
            CanvasStatus::Loading => (
                "Reading workspace".into(),
                "Files and dependencies are being prepared.".into(),
            ),
            CanvasStatus::Error => (
                "Canvas couldn’t be prepared".into(),
                self.error
                    .clone()
                    .unwrap_or_else(|| "Try loading the workspace again.".into()),
            ),
            CanvasStatus::Ready => ("".into(), "".into()),
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .p_8()
            .child(
                div()
                    .h_8()
                    .when(self.status() == CanvasStatus::Loading, |element| {
                        element.child(Spinner::new())
                    }),
            )
            .child(div().text_lg().font_semibold().child(title))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(detail),
            )
    }
}
