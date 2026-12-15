use codeview_commands::HumanOrigin;
use codeview_workspace::WorkspaceStatus;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::commands::AppCommand;
use super::shell::CodeView;

enum Status {
    Ready(usize),
    Loading(SharedString),
    Retry(SharedString),
    Open(SharedString),
    Opening,
}

struct Presentation {
    label: SharedString,
    action: Option<(&'static str, &'static str, AppCommand)>,
    ready: bool,
}

fn progress_label(
    stage: codeview_workspace::OperationStage,
    completed: usize,
    total: usize,
) -> SharedString {
    match total {
        0 => format!("{stage:?} {completed}"),
        _ => format!("{stage:?} {completed}/{total}"),
    }
    .into()
}

impl Status {
    fn from_operation(
        operation: &WorkspaceStatus,
        file_count: usize,
        failure: Option<&str>,
    ) -> Option<Self> {
        match operation {
            WorkspaceStatus::Loading(progress) => Some(Self::Loading(progress_label(
                progress.stage(),
                progress.completed(),
                progress.total(),
            ))),
            WorkspaceStatus::Ready { .. } => Some(Self::Ready(file_count)),
            WorkspaceStatus::Cancelled { .. } => Some(Self::Retry("Scan cancelled".into())),
            WorkspaceStatus::Partial { .. } | WorkspaceStatus::Failed { .. } => {
                Some(Self::Retry(failure.unwrap_or("Scan incomplete").into()))
            }
            _ => None,
        }
    }

    fn presentation(self) -> Presentation {
        let ready = matches!(self, Self::Ready(_));
        let (label, action) = match self {
            Self::Ready(1) => ("1 file".into(), None),
            Self::Ready(count) => (format!("{count} files").into(), None),
            Self::Opening => ("Opening folder…".into(), None),
            Self::Loading(text) => (
                text,
                Some(("workspace-cancel", "Cancel", AppCommand::Cancel)),
            ),
            Self::Retry(text) => (text, Some(("workspace-retry", "Retry", AppCommand::Rescan))),
            Self::Open(text) => (
                text,
                Some(("workspace-reopen", "Open folder…", AppCommand::OpenFolder)),
            ),
        };
        Presentation {
            label,
            action,
            ready,
        }
    }
}

impl CodeView {
    fn workspace_status(&self) -> Option<Status> {
        if self.opening {
            return Some(Status::Opening);
        }
        let Some(snapshot) = &self.snapshot else {
            return self.error.clone().map(Status::Open);
        };
        if snapshot.status().is_terminal()
            && let Some(error) = &self.error
        {
            return Some(Status::Retry(error.clone()));
        }
        let failure = snapshot
            .failures()
            .first()
            .map(codeview_workspace::WorkspaceFailure::message);
        Status::from_operation(snapshot.status(), snapshot.source().len(), failure)
    }

    pub(super) fn render_status(&self, cx: &Context<'_, Self>) -> Option<impl IntoElement> {
        let status = self.workspace_status()?;
        if !self.left_visible && matches!(status, Status::Ready(_)) {
            return None;
        }
        let Presentation {
            label,
            action,
            ready,
        } = status.presentation();
        Some(
            h_flex()
                .id("workspace-status")
                .role(Role::Status)
                .aria_label(label.clone())
                .test_support()
                .flex_shrink_0()
                .gap_2()
                .mx_1()
                .when(!self.left_visible, |row| {
                    row.absolute()
                        .left_4()
                        .top_4()
                        .w_72()
                        .p_2()
                        .bg(cx.theme().popover)
                        .rounded(cx.theme().radius)
                })
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .when(ready, |row| {
                    row.child(
                        Icon::new(IconName::CircleCheck)
                            .small()
                            .text_color(cx.theme().success),
                    )
                })
                .child(
                    div()
                        .id("workspace-status-detail")
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(label.clone())
                        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx)),
                )
                .when_some(action, |element, (id, title, command)| {
                    element.child(Button::new(id).ghost().xsmall().label(title).on_click(
                        cx.listener(move |view, _, window, cx| {
                            view.dispatch(command, HumanOrigin::Panel, window, cx);
                        }),
                    ))
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use codeview_model::OperationId;
    use codeview_workspace::{OperationStage, WorkspaceStatus};

    use super::{AppCommand, Status};

    #[test]
    fn failed_scan_shows_reason_and_offers_rescan() {
        let failed = WorkspaceStatus::Failed {
            operation: OperationId::new(),
        };
        let reason = "Permission denied";
        let row = Status::from_operation(&failed, 0, Some(reason))
            .expect("ошибка сканирования должна быть видна")
            .presentation();

        assert_eq!(row.label, reason);
        assert_eq!(
            row.action,
            Some(("workspace-retry", "Retry", AppCommand::Rescan))
        );
        assert!(!row.ready);
    }

    #[test]
    fn cancellation_replaces_cancel_with_retry() {
        let loading = Status::Loading("Scanning 3".into()).presentation();
        assert_eq!(
            loading.action,
            Some(("workspace-cancel", "Cancel", AppCommand::Cancel))
        );

        let cancelled = WorkspaceStatus::Cancelled {
            operation: OperationId::new(),
        };
        let row = Status::from_operation(&cancelled, 3, None)
            .expect("отмена должна быть видна")
            .presentation();

        assert_eq!(row.label, "Scan cancelled");
        assert_eq!(
            row.action,
            Some(("workspace-retry", "Retry", AppCommand::Rescan))
        );
    }

    #[test]
    fn open_error_offers_folder_picker_instead_of_rescan() {
        let row = Status::Open("Folder unavailable".into()).presentation();
        assert_eq!(
            row.action,
            Some(("workspace-reopen", "Open folder…", AppCommand::OpenFolder))
        );
    }

    #[test]
    fn inventory_progress_omits_unknown_total() {
        assert_eq!(
            super::progress_label(OperationStage::Inventory, 175_104, 0),
            "Inventory 175104"
        );
        assert_eq!(
            super::progress_label(OperationStage::Analyzing, 3, 10),
            "Analyzing 3/10"
        );
    }
}
