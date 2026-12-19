use std::collections::BTreeSet;

use codeview_model::RootId;
use codeview_persistence::{WorkspaceRoot, WorkspaceSettings};
use codeview_workspace::{OperationStage, RevisionSnapshot, WorkspaceFailure, WorkspaceStatus};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::{Popover, PopoverState};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity, div, rems,
};

use super::progress_label;
use crate::app::shell::CodeView;

#[derive(Debug, Default, PartialEq, Eq)]
struct AnalysisActions {
    retry: bool,
    details: bool,
    cancel: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AnalysisProgress {
    stage: OperationStage,
    completed: usize,
    total: usize,
}

impl AnalysisProgress {
    const fn new(stage: OperationStage, completed: usize, total: usize) -> Self {
        Self {
            stage,
            completed,
            total,
        }
    }

    fn label(&self) -> SharedString {
        progress_label(self.stage, self.completed, self.total)
    }

    fn percentage(&self) -> Option<f32> {
        let completed = self.completed.min(self.total);
        let percentage = completed.saturating_mul(100).checked_div(self.total)?;
        let percentage = u16::try_from(percentage).unwrap_or(100);
        Some(f32::from(percentage))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FailurePresentation {
    path: SharedString,
    message: SharedString,
}

impl FailurePresentation {
    fn new(root: &WorkspaceRoot, failure: Option<&WorkspaceFailure>) -> Self {
        let path = failure.and_then(WorkspaceFailure::file).map_or_else(
            || root.path().to_path_buf(),
            |file| file.path().resolve(root.path()),
        );
        let message = failure.map_or("Scan incomplete", WorkspaceFailure::message);
        Self {
            path: path.to_string_lossy().into_owned().into(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AnalysisOperation {
    Pending,
    Running(AnalysisProgress),
    Ready(usize),
    Failed(Option<FailurePresentation>),
    Cancelled,
}

impl AnalysisOperation {
    fn from_status(
        status: &WorkspaceStatus,
        file_count: usize,
        failure: Option<FailurePresentation>,
    ) -> Self {
        match status {
            WorkspaceStatus::Loading(progress) => Self::Running(AnalysisProgress::new(
                progress.stage(),
                progress.completed(),
                progress.total(),
            )),
            WorkspaceStatus::Ready { .. } => Self::Ready(file_count),
            WorkspaceStatus::Partial { .. } | WorkspaceStatus::Failed { .. } => {
                Self::Failed(failure)
            }
            WorkspaceStatus::Cancelled { .. } => Self::Cancelled,
            _ => Self::Pending,
        }
    }

    fn actions(&self) -> AnalysisActions {
        match self {
            Self::Running(_) => AnalysisActions {
                cancel: true,
                ..AnalysisActions::default()
            },
            Self::Failed(failure) => AnalysisActions {
                retry: true,
                details: failure.is_some(),
                cancel: false,
            },
            Self::Cancelled => AnalysisActions {
                retry: true,
                ..AnalysisActions::default()
            },
            Self::Pending | Self::Ready(_) => AnalysisActions::default(),
        }
    }

    fn progress_label(&self) -> Option<SharedString> {
        match self {
            Self::Running(progress) => Some(progress.label()),
            _ => None,
        }
    }

    const fn failure(&self) -> Option<&FailurePresentation> {
        match self {
            Self::Failed(failure) => failure.as_ref(),
            _ => None,
        }
    }

    fn ready_label(&self) -> Option<SharedString> {
        match self {
            Self::Ready(1) => Some("1 file".into()),
            Self::Ready(count) => Some(format!("{count} files").into()),
            _ => None,
        }
    }
}

struct RootAnalysis {
    id: RootId,
    name: SharedString,
    path: SharedString,
    operation: AnalysisOperation,
}

impl RootAnalysis {
    fn from_snapshot(root: &WorkspaceRoot, snapshot: Option<&RevisionSnapshot>) -> Self {
        let operation = snapshot.map_or(AnalysisOperation::Pending, |snapshot| {
            let failure = match snapshot.status() {
                WorkspaceStatus::Partial { .. } | WorkspaceStatus::Failed { .. } => {
                    Some(FailurePresentation::new(root, snapshot.failures().first()))
                }
                _ => None,
            };
            AnalysisOperation::from_status(snapshot.status(), snapshot.source().len(), failure)
        });
        let name = root
            .path()
            .file_name()
            .unwrap_or_else(|| root.path().as_os_str())
            .to_string_lossy()
            .into_owned();
        Self {
            id: root.id(),
            name: name.into(),
            path: root.path().to_string_lossy().into_owned().into(),
            operation,
        }
    }
}

#[derive(Clone, Copy)]
struct AnalysisView<'a> {
    owner: &'a WeakEntity<CodeView>,
    popover: &'a WeakEntity<PopoverState>,
    expanded: &'a Entity<BTreeSet<RootId>>,
    cx: &'a App,
}

fn element_id(prefix: &str, id: RootId) -> SharedString {
    format!("{prefix}-{}", id.as_uuid()).into()
}

pub(super) fn analysis_popover(owner: WeakEntity<CodeView>, label: SharedString) -> Popover {
    let tooltip = label.clone();
    Popover::new("workspace-analysis")
        .anchor(Anchor::TopLeft)
        .trigger(
            Button::new("workspace-status-detail")
                .ghost()
                .xsmall()
                .flex_1()
                .min_w_0()
                .label(label)
                .tooltip(tooltip),
        )
        .content(move |_, window, cx| {
            let expanded = window.use_keyed_state("workspace-analysis-details", cx, |_, _| {
                BTreeSet::<RootId>::default()
            });
            let popover = cx.entity().downgrade();
            let body = owner.upgrade().map_or_else(
                || {
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child("Workspace is no longer open.")
                        .into_any_element()
                },
                |owner| {
                    let view = AnalysisView {
                        owner: &owner.downgrade(),
                        popover: &popover,
                        expanded: &expanded,
                        cx,
                    };
                    owner.read(cx).render_analysis(view).into_any_element()
                },
            );
            v_flex()
                .w(rems(24.))
                .max_h(rems(30.))
                .overflow_y_scrollbar()
                .gap_3()
                .p_4()
                .bg(cx.theme().popover)
                .child(
                    h_flex().justify_between().child(
                        div()
                            .id("project-analysis")
                            .test_support()
                            .aria_label("Project analysis")
                            .text_sm()
                            .font_semibold()
                            .child("Project analysis"),
                    ),
                )
                .child(body)
                .child(
                    Button::new("analysis-close")
                        .ghost()
                        .xsmall()
                        .label("Close")
                        .on_click(move |_, window, cx| {
                            if let Some(popover) = popover.upgrade() {
                                popover.update(cx, |state: &mut PopoverState, cx| {
                                    state.dismiss(window, cx);
                                });
                            }
                        }),
                )
        })
}

impl CodeView {
    fn render_analysis(&self, view: AnalysisView<'_>) -> Div {
        let cx = view.cx;
        let roots = self.settings.as_ref().map(WorkspaceSettings::roots);
        v_flex()
            .gap_4()
            .min_w_0()
            .when(roots.is_none_or(<[_]>::is_empty), |panel| {
                panel.child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child("No workspace roots are open."),
                )
            })
            .children(roots.into_iter().flatten().map(|root| {
                let snapshot = self.snapshot_for(root.id());
                let analysis = RootAnalysis::from_snapshot(root, snapshot.as_deref());
                view.render_root(analysis)
            }))
    }
}

impl AnalysisView<'_> {
    fn render_root(self, analysis: RootAnalysis) -> AnyElement {
        let cx = self.cx;
        let id = analysis.id;
        let actions = analysis.operation.actions();
        let is_expanded = self.expanded.read(cx).contains(&id);
        let failure = analysis.operation.failure().cloned();
        let mut row = v_flex()
            .id(element_id("analysis-root", id))
            .test_support()
            .gap_2()
            .min_w_0()
            .child(div().text_sm().font_semibold().child(analysis.name))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(analysis.path),
            );
        if let Some(label) = analysis.operation.progress_label() {
            row = row.child(div().text_xs().child(label));
        }
        if let AnalysisOperation::Running(progress) = &analysis.operation {
            let percentage = progress.percentage();
            row = row.child(
                Progress::new(element_id("analysis-progress", id))
                    .small()
                    .loading(percentage.is_none())
                    .when_some(percentage, Progress::value),
            );
        }
        if let Some(label) = analysis.operation.ready_label() {
            row = row.child(div().text_xs().child(label));
        }
        if matches!(analysis.operation, AnalysisOperation::Cancelled) {
            row = row.child(div().text_xs().child("Analysis cancelled"));
        }
        if matches!(analysis.operation, AnalysisOperation::Pending) {
            row = row.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Waiting for analysis…"),
            );
        }
        if let Some(failure) = &failure {
            row = row.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(failure.path.clone()),
            );
        }
        row.child(self.render_actions(id, (actions, is_expanded)))
            .when_some(failure.filter(|_| is_expanded), |row, failure| {
                row.child(
                    div()
                        .id(element_id("analysis-details-message", id))
                        .test_support()
                        .aria_label(failure.message.clone())
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(failure.message),
                )
            })
            .into_any_element()
    }

    fn render_actions(self, id: RootId, (actions, is_expanded): (AnalysisActions, bool)) -> Div {
        h_flex()
            .flex_wrap()
            .gap_2()
            .when(actions.retry, |actions| {
                let owner = self.owner.clone();
                actions.child(
                    Button::new(element_id("analysis-retry", id))
                        .outline()
                        .xsmall()
                        .label("Retry")
                        .on_click(move |_, _, cx| {
                            if let Some(owner) = owner.upgrade() {
                                owner.update(cx, |view, cx| view.retry_root(id, cx));
                            }
                        }),
                )
            })
            .when(actions.details, |buttons| {
                let expanded = self.expanded.clone();
                let popover = self.popover.clone();
                buttons.child(
                    Button::new(element_id("analysis-details", id))
                        .ghost()
                        .xsmall()
                        .label(if is_expanded {
                            "Hide details"
                        } else {
                            "Details…"
                        })
                        .on_click(move |_, _, cx| {
                            expanded.update(cx, |expanded, _| {
                                if !expanded.remove(&id) {
                                    expanded.insert(id);
                                }
                            });
                            if let Some(popover) = popover.upgrade() {
                                popover.update(cx, |_, cx| cx.notify());
                            }
                        }),
                )
            })
            .when(actions.cancel, |actions| {
                let owner = self.owner.clone();
                actions.child(
                    Button::new(element_id("analysis-cancel", id))
                        .outline()
                        .xsmall()
                        .label("Cancel analysis")
                        .on_click(move |_, _, cx| {
                            if let Some(owner) = owner.upgrade() {
                                owner.update(cx, |view, cx| view.cancel_root(id, cx));
                            }
                        }),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use codeview_model::OperationId;
    use codeview_workspace::{OperationStage, WorkspaceStatus};

    use super::{AnalysisActions, AnalysisOperation, AnalysisProgress, FailurePresentation};

    #[test]
    fn running_analysis_shows_counts_and_allows_cancellation() {
        // Given: известны этап и число обработанных файлов.
        let progress = AnalysisProgress::new(OperationStage::Analyzing, 3, 10);
        let operation = AnalysisOperation::Running(progress);

        // When: панель определяет представление и доступные действия.
        let actions = operation.actions();

        // Then: счётчики видны, а отмена относится к текущему корню.
        assert_eq!(operation.progress_label(), Some("Analyzing 3/10".into()));
        assert_eq!(
            actions,
            AnalysisActions {
                retry: false,
                details: false,
                cancel: true,
            }
        );
    }

    #[test]
    fn failed_analysis_preserves_path_details_and_retry() {
        // Given: ошибка чтения связана с конкретным путём.
        let failed = WorkspaceStatus::Failed {
            operation: OperationId::new(),
        };
        let failure = FailurePresentation {
            path: "src/generated".into(),
            message: "Permission denied".into(),
        };

        // When: панель проецирует terminal snapshot.
        let operation = AnalysisOperation::from_status(&failed, 8, Some(failure.clone()));

        // Then: путь и причина не заменяются общим сообщением.
        assert_eq!(operation.failure(), Some(&failure));
        assert_eq!(
            operation.actions(),
            AnalysisActions {
                retry: true,
                details: true,
                cancel: false,
            }
        );
    }

    #[test]
    fn cancelled_analysis_offers_retry_without_failure_details() {
        // Given: writer подтвердил отмену анализа корня.
        let cancelled = WorkspaceStatus::Cancelled {
            operation: OperationId::new(),
        };

        // When: панель строит действия для terminal snapshot.
        let operation = AnalysisOperation::from_status(&cancelled, 4, None);

        // Then: доступен только повтор, без ложной ошибки и повторной отмены.
        assert_eq!(
            operation.actions(),
            AnalysisActions {
                retry: true,
                details: false,
                cancel: false,
            }
        );
        assert_eq!(operation.failure(), None);
    }

    #[test]
    fn ready_analysis_keeps_file_count_without_task_actions() {
        // Given: анализ корня завершён без ошибок.
        let ready = WorkspaceStatus::Ready {
            operation: OperationId::new(),
        };

        // When: панель проецирует готовый snapshot.
        let operation = AnalysisOperation::from_status(&ready, 12, None);

        // Then: существующий статус файлов сохраняется без лишних кнопок.
        assert_eq!(operation.ready_label(), Some("12 files".into()));
        assert_eq!(operation.actions(), AnalysisActions::default());
    }

    #[test]
    fn status_strip_updates_and_dismisses_open_project_analysis() -> anyhow::Result<()> {
        use std::{
            sync::Arc,
            time::{Duration, Instant},
        };

        use codeview_canvas::CanvasStatus;
        use codeview_model::RootId;
        use codeview_persistence::{AppDirectories, WorkspaceRoot, WorkspaceSettings};
        use gpui_kit::assets::AllAssets;
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{AppContext as _, HeadlessAppContext, NoopTextSystem, px, size};

        use crate::app::test_support::open_headless_window;
        use crate::{CodeView, bind_keys, install_theme};

        // Given: CodeView завершил запуск без открытого проекта.
        let storage = tempfile::tempdir()?;
        let dirs = AppDirectories::from_roots(
            &storage.path().join("support"),
            &storage.path().join("cache"),
        );
        let mut cx =
            HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(AllAssets));
        cx.update(|cx| {
            gpui_kit::init(cx);
            install_theme(cx);
            bind_keys(cx);
        });
        let (window, view) =
            open_headless_window(&mut cx, size(px(1280.), px(720.)), |window, cx| {
                cx.new(|cx| CodeView::new((window, cx), dirs, None))
            });
        let started = Instant::now();
        loop {
            cx.run_until_parked();
            if cx.update(|cx| {
                let view = view.read(cx);
                view.preferences_ready && !view.workspace_load.opening
            }) {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(8),
                "CodeView не завершил запуск без открытого проекта"
            );
            std::thread::yield_now();
        }
        cx.update(|cx| {
            view.update(cx, |view, cx| {
                view.workspace_load.opening = true;
                view.canvas.update(cx, |canvas, cx| {
                    canvas.set_status(CanvasStatus::Ready, cx);
                });
                cx.notify();
            });
        });

        // When: пользователь открывает задачи через настоящий status trigger.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("workspace-status-detail", cx);
        })?;
        cx.run_until_parked();

        // Then: открытая панель получает новые корни и закрывается клавишей Escape.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("project-analysis").visible());
        })?;
        let root = WorkspaceRoot::new(RootId::new(), storage.path().join("project"))?;
        let root_id = root.id();
        cx.update(|cx| {
            view.update(cx, |view, cx| {
                view.settings = Some(WorkspaceSettings::new(root));
                cx.notify();
            });
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .find(format!("analysis-root-{}", root_id.as_uuid()))
                    .visible()
            );
            window.press("escape", cx);
        })?;
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("project-analysis").is_none());
        })?;
        Ok(())
    }
}
