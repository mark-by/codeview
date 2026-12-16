use gpui_kit::component::{
    ActiveTheme, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, button::Button,
    h_flex, spinner::Spinner, switch::Switch, v_flex,
};
use gpui_kit::{App, Div, Entity, ParentElement as _, Styled as _, div};

use super::{
    CodeView, Phase,
    client::{CURRENT, Client},
};

impl CodeView {
    pub(crate) fn update_controls(&self, owner: &Entity<Self>, cx: &App) -> Div {
        let target = owner.downgrade();
        let toggle = Switch::new("updates-automatic")
            .small()
            .accessibility_label("Check for updates automatically")
            .checked(self.automatic_updates())
            .disabled(!self.preferences_ready)
            .on_change(move |checked, _, cx| {
                if let Some(owner) = target.upgrade() {
                    owner.update(cx, |view, cx| {
                        view.preferences.automatic_updates = Some(*checked);
                        view.save_preferences(cx);
                    });
                }
            });
        let detail = if matches!(self.updates.phase, Phase::Current) {
            "CodeView is up to date.".to_owned()
        } else {
            last_checked(self.preferences.updates_checked_at)
        };
        let check = check_button("updates-check", "Check for updates", owner)
            .disabled(!self.preferences_ready || !self.updates.phase.can_check());
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .justify_between()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(format!("CodeView {CURRENT}")),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(detail),
                            ),
                    )
                    .child(check),
            )
            .children(self.update_result(owner, cx))
            .child(
                h_flex()
                    .gap_3()
                    .pt_4()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .text_sm()
                            .child("Check for updates automatically")
                            .child(
                                div()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Show a notification when a new version is available."),
                            ),
                    )
                    .child(toggle),
            )
    }

    fn update_result(&self, owner: &Entity<Self>, cx: &App) -> Option<Div> {
        let row = h_flex().gap_2().flex_wrap().text_sm();
        let message = match &self.updates.phase {
            Phase::Idle | Phase::Current => return None,
            Phase::Checking => {
                return Some(
                    row.child(Spinner::new().small())
                        .child("Checking for updates…"),
                );
            }
            Phase::CheckFailed(error) => {
                return Some(
                    row.justify_between()
                        .child(div().text_color(cx.theme().danger).child(*error))
                        .child(check_button("updates-retry", "Retry", owner)),
                );
            }
            Phase::Available(release) => format!("CodeView {} is available.", release.version),
            Phase::Failed(..) => "Update failed".to_owned(),
            Phase::Installing(version, _) => format!("Installing CodeView {version}"),
            Phase::Ready(version, _) => format!("CodeView {version} is ready."),
        };
        let target = owner.downgrade();
        let view = Button::new("updates-view")
            .small()
            .outline()
            .label("View update…")
            .on_click(move |_, window, cx| {
                if let Some(owner) = target.upgrade() {
                    window.close_dialog(cx);
                    owner.update(cx, |view, cx| {
                        view.updates.open = true;
                        cx.notify();
                    });
                }
            });
        Some(row.justify_between().child(message).child(view))
    }
}

fn check_button(id: &'static str, label: &'static str, owner: &Entity<CodeView>) -> Button {
    let target = owner.downgrade();
    Button::new(id)
        .small()
        .outline()
        .label(label)
        .on_click(move |_, _, cx| {
            if let Some(owner) = target.upgrade() {
                owner.update(cx, |view, cx| view.check_updates(Client::configured(), cx));
            }
        })
}

fn last_checked(seconds: Option<i64>) -> String {
    let Some(time) = seconds.and_then(|value| jiff::Timestamp::from_second(value).ok()) else {
        return "Never checked".to_owned();
    };
    format!("Last checked {}", time.strftime("%Y-%m-%d %H:%M UTC"))
}
