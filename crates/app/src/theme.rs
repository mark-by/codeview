use codeview_persistence::Appearance;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Window, px, rgb};

/// Применяет оформление, не меняя состояние и геометрию canvas.
pub(crate) fn apply(appearance: &Appearance, window: &mut Window, cx: &mut App) {
    let mode = if appearance.light {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    Theme::change(mode, Some(window), cx);
    if !appearance.light {
        install_dark_palette(cx);
    }
    let interface_size = if appearance.compact { 16. } else { 18. };
    let code_size = f32::from(appearance.text_size);
    let interface_font = appearance.interface_font.clone();
    let code_font = appearance.code_font.clone();
    let defaults = Theme::default();
    let default_interface_font = defaults.font_family.clone();
    let default_code_font = defaults.mono_font_family.clone();
    Theme::update(cx, |theme| {
        theme.font_family = interface_font.map_or(default_interface_font, Into::into);
        theme.mono_font_family = code_font.map_or(default_code_font, Into::into);
        theme.font_size = px(interface_size);
        theme.mono_font_size = px(code_size);
    });
    window.set_rem_size(px(interface_size));
    window.refresh();
}

/// Устанавливает тёмную продуктовую палитру до создания окна.
pub fn install(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    install_dark_palette(cx);
}

fn install_dark_palette(cx: &mut App) {
    Theme::update(cx, |theme| {
        theme.background = rgb(0x0002_0202).into();
        theme.title_bar = rgb(0x0019_1c22).into();
        theme.title_bar_border = rgb(0x0034_3943).into();
        theme.status_bar = rgb(0x0019_1c22).into();
        theme.status_bar_border = rgb(0x0034_3943).into();
        theme.window_border = rgb(0x0034_3943).into();

        theme.sidebar = rgb(0x0019_1c22).into();
        theme.sidebar_border = rgb(0x0034_3943).into();
        theme.sidebar_accent = rgb(0x0020_423e).into();
        theme.popover = rgb(0x0012_1214).into();
        theme.group_box = rgb(0x0019_1c22).into();
        theme.secondary = rgb(0x000c_0c0c).into();
        theme.secondary_hover = rgb(0x0012_1214).into();
        theme.secondary_active = rgb(0x001a_1a1c).into();

        theme.border = rgb(0x001a_1a1c).into();
        theme.input = rgb(0x0024_2932).into();
        theme.button = rgb(0x0012_1214).into();
        theme.button_hover = rgb(0x001a_1a1c).into();
        theme.button_active = rgb(0x001a_1a1c).into();
        theme.accent = rgb(0x0020_423e).into();
        theme.colors.list = rgb(0x0009_090b).into();
        theme.list_head = rgb(0x0012_1214).into();
        theme.list_hover = rgb(0x0012_1214).into();
        theme.list_active = rgb(0x001a_1a1c).into();
        theme.tab = rgb(0x0009_090b).into();
        theme.tab_bar = rgb(0x0009_090b).into();
        theme.tab_bar_segmented = rgb(0x0012_1214).into();
        theme.tab_active = rgb(0x001a_1a1c).into();
        theme.scrollbar = rgb(0x0002_0202).into();
        theme.scrollbar_thumb = rgb(0x001a_1a1c).into();

        theme.primary = rgb(0x0000_ffb2).into();
        theme.primary_hover = rgb(0x0022_ffd3).into();
        theme.primary_active = rgb(0x0022_ffd3).into();
        theme.primary_foreground = rgb(0x0002_0202).into();
        theme.button_primary = rgb(0x0000_ffb2).into();
        theme.button_primary_hover = rgb(0x0022_ffd3).into();
        theme.button_primary_active = rgb(0x0022_ffd3).into();
        theme.button_primary_foreground = rgb(0x0002_0202).into();
        theme.sidebar_primary = rgb(0x0000_ffb2).into();
        theme.sidebar_primary_foreground = rgb(0x0002_0202).into();
        theme.selection = rgb(0x0022_ffd3).into();
        theme.list_active_border = rgb(0x0022_ffd3).into();
        theme.ring = rgb(0x0022_ffd3).into();
        theme.caret = rgb(0x0022_ffd3).into();
        theme.link = rgb(0x0022_ffd3).into();
        theme.link_hover = rgb(0x0022_ffd3).into();
        theme.link_active = rgb(0x0022_ffd3).into();
    });
}

#[cfg(test)]
mod tests {
    use codeview_canvas::CanvasView;
    use codeview_persistence::Appearance;
    use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode};
    use gpui_kit::{AppContext as _, TestAppContext, WindowOptions, px, rgb};

    use super::{apply, install};

    #[gpui_kit::test]
    fn apply_updates_mode_fonts_and_comfortable_interface_scale(cx: &mut TestAppContext) {
        // Arrange: приложение запущено с исходной тёмной темой.
        let (window, _canvas) = cx.update(|cx| {
            gpui_kit::init(cx);
            install(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| CanvasView::new(window, cx))
            })
            .expect("открыть headless-окно оформления")
        });
        let mut appearance = Appearance::default();
        appearance.light = true;
        appearance.interface_font = Some("Test Interface".into());
        appearance.code_font = Some("Test Code".into());
        appearance.text_size = 16;
        appearance.compact = false;

        // Act: применяем пользовательское оформление к существующему окну.
        cx.update_window(window, |_, window, cx| {
            apply(&appearance, window, cx);
        })
        .expect("применить оформление");

        // Assert: меняются тема, оба шрифта, кегль кода и rem интерфейса.
        cx.update(|cx| {
            let theme = Theme::global(cx);
            assert_eq!(theme.mode, ThemeMode::Light);
            assert_eq!(theme.font_family.as_ref(), "Test Interface");
            assert_eq!(theme.mono_font_family.as_ref(), "Test Code");
            assert_eq!(theme.mono_font_size, px(16.));
            assert_eq!(theme.font_size, px(18.));
        });
        cx.update_window(window, |_, window, _| {
            assert_eq!(window.rem_size(), px(18.));
        })
        .expect("проверить rem окна");
    }

    #[gpui_kit::test]
    fn apply_defaults_restore_compact_dark_product_palette(cx: &mut TestAppContext) {
        // Arrange: в тёмной теме выбраны другие шрифты и масштаб.
        let (window, _canvas) = cx.update(|cx| {
            gpui_kit::init(cx);
            install(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| CanvasView::new(window, cx))
            })
            .expect("открыть headless-окно оформления")
        });
        let (default_interface, default_code) = cx.update(|cx| {
            let theme = Theme::global(cx);
            (theme.font_family.clone(), theme.mono_font_family.clone())
        });
        let mut custom = Appearance::default();
        custom.interface_font = Some("Custom Interface".into());
        custom.code_font = Some("Custom Code".into());
        custom.compact = false;
        cx.update_window(window, |_, window, cx| {
            apply(&custom, window, cx);
        })
        .expect("выбрать пользовательские шрифты");

        // Act: применяем только стандартные значения оформления.
        cx.update_window(window, |_, window, cx| {
            apply(&Appearance::default(), window, cx);
        })
        .expect("сбросить оформление");

        // Assert: восстановлены тёмная продуктовая палитра и компактный масштаб.
        cx.update(|cx| {
            let theme = cx.theme();
            assert_eq!(theme.mode, ThemeMode::Dark);
            assert_eq!(theme.background, rgb(0x0002_0202).into());
            assert_eq!(theme.font_size, px(16.));
            assert_eq!(theme.mono_font_size, px(14.));
            assert_eq!(theme.font_family, default_interface);
            assert_eq!(theme.mono_font_family, default_code);
        });
        cx.update_window(window, |_, window, _| {
            assert_eq!(window.rem_size(), px(16.));
        })
        .expect("проверить компактный rem");
    }
}
