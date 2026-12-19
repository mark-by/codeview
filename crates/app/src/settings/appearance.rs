use codeview_persistence::Appearance;
use gpui_kit::component::{
    IconName, Sizable as _,
    button::Button,
    menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    switch::Switch,
    v_flex,
};
use gpui_kit::{
    App, Context, Div, Entity, IntoElement, ParentElement as _, SharedString, Styled as _,
    WeakEntity, Window, div, rems,
};

use gpui_kit::assets::IconName as AssetIconName;

use super::{super::shell::CodeView, setting_row};

mod preview;

const TEXT_SIZES: [u16; 7] = [10, 12, 14, 16, 18, 20, 24];
const MAXIMUM_CODE_TEXT_SIZES: [u16; 6] = [24, 32, 48, 64, 96, 224];
const SYSTEM_FONT: &str = "System default";

#[derive(Clone, Copy)]
enum FontTarget {
    Interface,
    Code,
}

#[derive(Clone, Copy)]
struct TextSizeMenu {
    id: &'static str,
    current: u16,
    sizes: &'static [u16],
    update: fn(&mut Appearance, u16),
}

impl FontTarget {
    const fn id(self) -> &'static str {
        match self {
            Self::Interface => "appearance-interface-font",
            Self::Code => "appearance-code-font",
        }
    }

    fn selected(self, appearance: &Appearance) -> Option<&str> {
        match self {
            Self::Interface => appearance.interface_font.as_deref(),
            Self::Code => appearance.code_font.as_deref(),
        }
    }

    fn set(self, appearance: &mut Appearance, family: Option<String>) {
        match self {
            Self::Interface => appearance.interface_font = family,
            Self::Code => appearance.code_font = family,
        }
    }
}

impl CodeView {
    pub(super) fn appearance_controls(&self, owner: &Entity<Self>, cx: &App) -> Div {
        let current_light = self.preferences.appearance.light;
        let theme_owner = owner.clone();
        v_flex()
            .gap_0()
            .child(setting_row(
                "Theme",
                appearance_menu(
                    "appearance-theme",
                    if current_light { "Light" } else { "Dark" },
                    move |menu, _, _| {
                        [("Dark", false), ("Light", true)].into_iter().fold(
                            menu,
                            |menu, (label, light)| {
                                let owner = theme_owner.downgrade();
                                menu.item(
                                    PopupMenuItem::new(label)
                                        .checked(light == current_light)
                                        .on_click(move |_, window, cx| {
                                            update_appearance(&owner, (window, cx), |appearance| {
                                                appearance.light = light;
                                            });
                                        }),
                                )
                            },
                        )
                    },
                ),
                cx,
            ))
            .child(setting_row(
                "Interface font",
                self.font_menu(FontTarget::Interface, owner),
                cx,
            ))
            .child(setting_row(
                "Code font",
                self.font_menu(FontTarget::Code, owner),
                cx,
            ))
            .child(setting_row(
                "Code text size",
                text_size_menu(
                    owner,
                    TextSizeMenu {
                        id: "appearance-text-size",
                        current: self.preferences.appearance.text_size,
                        sizes: &TEXT_SIZES,
                        update: |appearance, size| appearance.text_size = size,
                    },
                ),
                cx,
            ))
            .child(setting_row(
                "Max code text size on canvas",
                text_size_menu(
                    owner,
                    TextSizeMenu {
                        id: "appearance-maximum-code-text-size",
                        current: self.preferences.appearance.maximum_code_text_size,
                        sizes: &MAXIMUM_CODE_TEXT_SIZES,
                        update: |appearance, size| appearance.maximum_code_text_size = size,
                    },
                ),
                cx,
            ))
            .child(setting_row(
                "Compact density",
                self.compact_control(owner),
                cx,
            ))
            .child(self.appearance_preview(cx))
            .child(
                div().pt_4().child(
                    Button::new("appearance-reset")
                        .small()
                        .outline()
                        .icon(AssetIconName::RotateCcw)
                        .label("Restore defaults")
                        .on_click({
                            let owner = owner.downgrade();
                            move |_, window, cx| {
                                update_appearance(&owner, (window, cx), |appearance| {
                                    *appearance = Appearance::default();
                                });
                            }
                        }),
                ),
            )
    }

    fn font_menu(&self, target: FontTarget, owner: &Entity<Self>) -> impl IntoElement {
        let selected = target
            .selected(&self.preferences.appearance)
            .map(str::to_owned);
        let owner = owner.clone();
        appearance_menu(
            target.id(),
            selected.clone().unwrap_or_else(|| SYSTEM_FONT.to_owned()),
            move |menu, _, cx| {
                let default_owner = owner.downgrade();
                let menu = menu.item(
                    PopupMenuItem::new(SYSTEM_FONT)
                        .checked(selected.is_none())
                        .on_click(move |_, window, cx| {
                            update_appearance(&default_owner, (window, cx), |appearance| {
                                target.set(appearance, None);
                            });
                        }),
                );
                cx.text_system()
                    .all_font_names()
                    .into_iter()
                    .fold(menu, |menu, family| {
                        let owner = owner.downgrade();
                        let checked = selected.as_deref() == Some(family.as_str());
                        let label = family.clone();
                        menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                            move |_, window, cx| {
                                update_appearance(&owner, (window, cx), |appearance| {
                                    target.set(appearance, Some(family.clone()));
                                });
                            },
                        ))
                    })
            },
        )
    }

    fn compact_control(&self, owner: &Entity<Self>) -> Switch {
        let owner = owner.downgrade();
        Switch::new("appearance-compact")
            .small()
            .accessibility_label("Compact density")
            .checked(self.preferences.appearance.compact)
            .on_change(move |compact, window, cx| {
                update_appearance(&owner, (window, cx), |appearance| {
                    appearance.compact = *compact;
                });
            })
    }
}

fn text_size_menu(owner: &Entity<CodeView>, control: TextSizeMenu) -> impl IntoElement {
    let owner = owner.downgrade();
    appearance_menu(
        control.id,
        format!("{} px", control.current),
        move |menu, _, _| {
            control.sizes.iter().copied().fold(menu, |menu, size| {
                let owner = owner.clone();
                let update = control.update;
                menu.item(
                    PopupMenuItem::new(format!("{size} px"))
                        .checked(size == control.current)
                        .on_click(move |_, window, cx| {
                            update_appearance(&owner, (window, cx), |appearance| {
                                update(appearance, size);
                            });
                        }),
                )
            })
        },
    )
}

fn appearance_menu(
    id: &'static str,
    label: impl Into<SharedString>,
    items: impl Fn(PopupMenu, &mut Window, &mut Context<'_, PopupMenu>) -> PopupMenu + 'static,
) -> impl IntoElement {
    Button::new(id)
        .small()
        .outline()
        .label(label)
        .icon(IconName::ChevronDown)
        .w(rems(12.))
        .dropdown_menu(items)
}

fn update_appearance(
    owner: &WeakEntity<CodeView>,
    (window, cx): (&mut Window, &mut App),
    update: impl FnOnce(&mut Appearance),
) {
    let Some(owner) = owner.upgrade() else {
        return;
    };
    owner.update(cx, |view, cx| {
        update(&mut view.preferences.appearance);
        view.apply_appearance(window, cx);
        view.save_preferences(cx);
    });
}
