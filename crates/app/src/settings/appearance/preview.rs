use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    TestSupportExt as _, div,
};

use super::super::super::shell::CodeView;

impl CodeView {
    pub(super) fn appearance_preview(&self, cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        let interface_font = self
            .preferences
            .appearance
            .interface_font
            .clone()
            .unwrap_or_else(|| theme.font_family.to_string());
        let code_font = self
            .preferences
            .appearance
            .code_font
            .clone()
            .unwrap_or_else(|| theme.mono_font_family.to_string());
        v_flex()
            .id("appearance-preview")
            .test_support()
            .w_full()
            .gap_2()
            .my_4()
            .p_4()
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius)
            .child(
                div()
                    .font_family(interface_font)
                    .text_size(theme.font_size)
                    .text_color(theme.foreground)
                    .child("Interface text"),
            )
            .child(
                div()
                    .font_family(code_font)
                    .text_size(theme.mono_font_size)
                    .text_color(theme.foreground)
                    .child("fn main() { println!(\"Code text\"); }"),
            )
    }
}
