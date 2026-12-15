use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, rgb};

/// Устанавливает тёмную продуктовую палитру до создания окна.
pub fn install(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.background = rgb(0x020202).into();
        theme.title_bar = rgb(0x191c22).into();
        theme.title_bar_border = rgb(0x343943).into();
        theme.status_bar = rgb(0x191c22).into();
        theme.status_bar_border = rgb(0x343943).into();
        theme.window_border = rgb(0x343943).into();

        theme.sidebar = rgb(0x191c22).into();
        theme.sidebar_border = rgb(0x343943).into();
        theme.sidebar_accent = rgb(0x20423e).into();
        theme.popover = rgb(0x121214).into();
        theme.group_box = rgb(0x191c22).into();
        theme.secondary = rgb(0x0c0c0c).into();
        theme.secondary_hover = rgb(0x121214).into();
        theme.secondary_active = rgb(0x1a1a1c).into();

        theme.border = rgb(0x1a1a1c).into();
        theme.input = rgb(0x242932).into();
        theme.button = rgb(0x121214).into();
        theme.button_hover = rgb(0x1a1a1c).into();
        theme.button_active = rgb(0x1a1a1c).into();
        theme.accent = rgb(0x20423e).into();
        theme.colors.list = rgb(0x09090b).into();
        theme.list_head = rgb(0x121214).into();
        theme.list_hover = rgb(0x121214).into();
        theme.list_active = rgb(0x1a1a1c).into();
        theme.tab = rgb(0x09090b).into();
        theme.tab_bar = rgb(0x09090b).into();
        theme.tab_bar_segmented = rgb(0x121214).into();
        theme.tab_active = rgb(0x1a1a1c).into();
        theme.scrollbar = rgb(0x020202).into();
        theme.scrollbar_thumb = rgb(0x1a1a1c).into();

        theme.primary = rgb(0x00ffb2).into();
        theme.primary_hover = rgb(0x22ffd3).into();
        theme.primary_active = rgb(0x22ffd3).into();
        theme.primary_foreground = rgb(0x020202).into();
        theme.button_primary = rgb(0x00ffb2).into();
        theme.button_primary_hover = rgb(0x22ffd3).into();
        theme.button_primary_active = rgb(0x22ffd3).into();
        theme.button_primary_foreground = rgb(0x020202).into();
        theme.sidebar_primary = rgb(0x00ffb2).into();
        theme.sidebar_primary_foreground = rgb(0x020202).into();
        theme.selection = rgb(0x22ffd3).into();
        theme.list_active_border = rgb(0x22ffd3).into();
        theme.ring = rgb(0x22ffd3).into();
        theme.caret = rgb(0x22ffd3).into();
        theme.link = rgb(0x22ffd3).into();
        theme.link_hover = rgb(0x22ffd3).into();
        theme.link_active = rgb(0x22ffd3).into();
    });
}
