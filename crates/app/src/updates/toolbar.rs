use gpui_kit::component::{
    ActiveTheme, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    popover::Popover,
    progress::Progress,
    spinner::Spinner,
    v_flex,
};
use gpui_kit::{Anchor, Context, Div, ParentElement as _, Styled as _, div, rems};

use super::{
    CodeView, Failure, Phase,
    client::{CURRENT, Transfer},
};

impl CodeView {
    pub(crate) fn update_toolbar(&self, cx: &Context<'_, Self>) -> Option<Popover> {
        let label = match &self.updates.phase {
            Phase::Idle | Phase::Checking | Phase::Current | Phase::CheckFailed(_) => return None,
            Phase::Available(_) => "Update available".to_owned(),
            Phase::Installing(_, progress) => progress.percent().map_or_else(
                || "Installing…".to_owned(),
                |value| format!("Installing… {value}%"),
            ),
            Phase::Failed(..) => "Update failed".to_owned(),
            Phase::Ready(..) => "Restart to update".to_owned(),
        };
        let color = match self.updates.phase {
            Phase::Failed(..) => cx.theme().danger,
            Phase::Installing(..) => cx.theme().primary,
            _ => cx.theme().success,
        };
        let trigger = Button::new("updates-toolbar")
            .small()
            .outline()
            .accessibility_label(label.clone())
            .child(div().size_2().rounded_full().bg(color))
            .child(label);
        Some(
            Popover::new("updates-popover")
                .anchor(Anchor::TopRight)
                .open(self.updates.open)
                .on_open_change(cx.listener(|view, open: &bool, _, cx| {
                    view.updates.open = *open;
                    cx.notify();
                }))
                .trigger(trigger)
                .child(self.update_card(cx)),
        )
    }

    fn update_card(&self, cx: &Context<'_, Self>) -> Div {
        let card = v_flex().w(rems(20.)).p_2().gap_2().text_sm();
        let (heading, detail, hint, action) = match &self.updates.phase {
            Phase::Available(release) => {
                let mut detail = format!("Current version: {CURRENT}");
                if let Some(size) = release.size {
                    detail.push_str("   ·   ");
                    detail.push_str(&megabytes(size));
                }
                (
                    format!("CodeView {} is available", release.version),
                    detail,
                    "You can keep working during installation.",
                    "Install",
                )
            }
            Phase::Ready(version, _) => (
                "Restart to finish updating".to_owned(),
                format!("CodeView {version} is ready."),
                "Restart CodeView to apply the update.",
                "Restart now",
            ),
            Phase::Failed(release, failure) => {
                let (heading, hint) = match failure {
                    Failure::Download => (
                        "Download interrupted",
                        "Check your connection and try again.",
                    ),
                    Failure::Install => (
                        "Installation failed",
                        "Check write access to CodeView.app and try again.",
                    ),
                };
                (
                    heading.to_owned(),
                    format!("CodeView {} was not installed.", release.version),
                    hint,
                    "Retry",
                )
            }
            Phase::Installing(version, progress) => return transfer_card(card, version, *progress),
            Phase::Idle | Phase::Checking | Phase::Current | Phase::CheckFailed(_) => return card,
        };
        let later = Button::new("updates-later")
            .small()
            .ghost()
            .label("Later")
            .on_click(cx.listener(|view, _, _, cx| {
                view.updates.open = false;
                cx.notify();
            }));
        let primary = Button::new("updates-confirm")
            .small()
            .primary()
            .label(action)
            .on_click(cx.listener(|view, _, _, cx| {
                if matches!(view.updates.phase, Phase::Ready(..)) {
                    view.restart_updated(cx);
                } else {
                    view.install_update(cx);
                }
            }));
        card.child(div().font_semibold().child(heading))
            .child(detail)
            .child(div().text_color(cx.theme().muted_foreground).child(hint))
            .child(
                h_flex()
                    .pt_2()
                    .gap_2()
                    .justify_end()
                    .child(later)
                    .child(primary),
            )
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1_000_000))
}

fn transfer_card(card: Div, version: &str, transfer: Transfer) -> Div {
    let received = megabytes(transfer.received);
    let detail = transfer.total.map_or_else(
        || format!("Downloaded {received}"),
        |size| {
            format!(
                "Downloading {} of {}",
                transfer.received.div_ceil(1_000_000),
                megabytes(size)
            )
        },
    );
    let bar = Progress::new("updates-progress").accessibility_label("Installing CodeView");
    let status = h_flex()
        .gap_2()
        .child(Spinner::new().small())
        .child("Installing…");
    let (bar, status) = match transfer.percent() {
        Some(percent) => (
            bar.value(f32::from(percent)),
            status.child(div().flex_1()).child(format!("{percent}%")),
        ),
        None => (bar.loading(true), status),
    };
    card.child(
        div()
            .font_semibold()
            .child(format!("Installing CodeView {version}")),
    )
    .child(detail)
    .child(bar)
    .child(status)
}
