use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use codeview_persistence::{AppDirectories, RecentWorkspace, WorkspaceStore};
use gpui_kit::assets::AllAssets;
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, HeadlessAppContext, NoopTextSystem, Point,
    WindowBounds, WindowOptions, px, size,
};

use crate::{CodeView, bind_keys, install_theme};

use super::{RecentProject, recent_subtitle};

fn remember_recent(store: &WorkspaceStore, projects: &[RecentProject]) {
    for project in projects {
        let entry = project.folder_count.map_or_else(
            || RecentWorkspace::folder(project.path.clone()),
            |folder_count| RecentWorkspace::workspace(project.path.clone(), folder_count),
        );
        store.remember(&entry).expect("запись recent Welcome");
    }
}

struct WelcomeUi {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    view: gpui_kit::Entity<CodeView>,
    _storage: tempfile::TempDir,
}

impl WelcomeUi {
    fn start(recent_projects: &[RecentProject]) -> Self {
        let storage = tempfile::tempdir().expect("изолированное хранилище Welcome");
        let directories = AppDirectories::from_roots(
            &storage.path().join("support"),
            &storage.path().join("cache"),
        );
        let store = WorkspaceStore::open(&directories).expect("хранилище recent Welcome");
        remember_recent(&store, recent_projects);
        let mut cx =
            HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(AllAssets));
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            install_theme(cx);
            bind_keys(cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Point::default(),
                        size(px(800.), px(510.)),
                    ))),
                    show: false,
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| CodeView::new((window, cx), directories, None)),
            )
            .expect("headless Welcome")
        });
        cx.run_until_parked();
        let deadline = Instant::now()
            .checked_add(Duration::from_secs(8))
            .expect("deadline Welcome");
        loop {
            cx.run_until_parked();
            let state = cx.update(|cx| {
                let view = view.read(cx);
                (
                    !view.workspace_load.opening
                        && view.preferences_ready
                        && view.recent_projects.len() == recent_projects.len()
                        && view
                            .recent_projects
                            .iter()
                            .all(|project| recent_projects.contains(project)),
                    view.workspace_load.opening,
                    view.preferences_ready,
                    view.recent_projects.clone(),
                    view.error.clone(),
                )
            });
            if state.0 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Welcome не загрузил recent projects: {state:?}"
            );
            std::thread::yield_now();
        }
        Self {
            cx,
            window,
            view,
            _storage: storage,
        }
    }

    fn frame<R>(&mut self, inspect: impl FnOnce(&CodeView, &mut gpui_kit::Window) -> R) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                self.view.read_with(cx, |view, _| inspect(view, window))
            })
            .expect("кадр Welcome")
    }

    fn click(&mut self, id: impl Into<String>) {
        let id = id.into();
        self.cx
            .update_window(self.window, |_, window, cx| window.click(id, cx))
            .expect("нажать control Welcome");
        self.cx.run_until_parked();
    }

    fn click_menu_item(&mut self, label: &str) {
        self.cx
            .update_window(self.window, |_, window, cx| {
                use gpui_kit::MouseButton;

                window.render_frame(cx);
                let position = window.find_by_label(label).bounds().center();
                window.pointer_down(position, MouseButton::Left, cx);
                window.pointer_up(position, MouseButton::Left, cx);
            })
            .expect("выбрать пункт меню Welcome");
        self.cx.run_until_parked();
    }
}

#[test]
fn folder_subtitle_shows_parent_and_project_name() {
    assert_eq!(
        recent_subtitle(&RecentProject {
            path: PathBuf::from("/Users/mark/pet/weldability_fortran"),
            title: "weldability_fortran".into(),
            folder_count: None,
        }),
        "pet / weldability_fortran"
    );
}

#[test]
fn workspace_subtitle_pluralizes_folder_count() {
    let project = |folder_count| RecentProject {
        path: PathBuf::from("/work/weld.codeview"),
        title: "Weld tools".into(),
        folder_count,
    };
    assert_eq!(recent_subtitle(&project(Some(1))), "Workspace · 1 folder");
    assert_eq!(recent_subtitle(&project(Some(3))), "Workspace · 3 folders");
}

#[test]
fn welcome_opens_a_recent_folder() {
    let project = tempfile::tempdir().expect("открываемый recent project");
    std::fs::write(project.path().join("main.rs"), "fn main() {}\n").expect("файл проекта");
    let key = project.path().to_string_lossy().into_owned();
    let mut ui = WelcomeUi::start(&[RecentProject {
        path: project.path().to_path_buf(),
        title: project
            .path()
            .file_name()
            .expect("имя recent project")
            .to_string_lossy()
            .into_owned(),
        folder_count: None,
    }]);

    ui.click(format!("welcome-recent-open:{key}"));

    ui.cx.update(|cx| {
        let view = ui.view.read(cx);
        assert!(view.workspace_load.opening || view.settings.is_some());
    });
    ui.frame(|_, window| {
        assert!(window.try_find("welcome-recent-projects").is_none());
    });
}

#[test]
fn welcome_exposes_commands_and_forgets_only_the_recent_entry() {
    let project = tempfile::tempdir().expect("каталог недавнего проекта");
    let path = project.path().join("codeview");
    std::fs::create_dir(&path).expect("каталог записи recent");
    std::fs::write(path.join("main.rs"), "fn main() {}\n").expect("файл recent");
    let key = path.to_string_lossy().into_owned();
    let open_id = format!("welcome-recent-open:{key}");
    let menu_id = format!("welcome-recent-menu:{key}");
    let subtitle_id = format!("welcome-recent-subtitle:{key}");
    let expected_subtitle = format!(
        "{} / codeview",
        project
            .path()
            .file_name()
            .expect("имя временного каталога")
            .to_string_lossy()
    );
    let mut ui = WelcomeUi::start(&[RecentProject {
        path: path.clone(),
        title: "codeview".into(),
        folder_count: None,
    }]);
    ui.frame(|_, window| {
        for id in [
            "navigation-open-folder",
            "navigation-open-workspace",
            "navigation-settings",
        ] {
            assert!(window.find(id).visible(), "control {id} должен быть виден");
        }
        assert!(window.find(open_id.clone()).visible());
        assert!(window.find(menu_id.clone()).visible());
        assert_eq!(
            window.find(subtitle_id).label(),
            Some(expected_subtitle.as_str())
        );
    });

    ui.click(menu_id);
    ui.click_menu_item("Remove from recent projects");

    ui.cx.update(|cx| {
        assert_eq!(ui.view.read(cx).recent_projects, Vec::new());
    });
    assert!(path.join("main.rs").exists());
}

#[test]
fn welcome_headless_layout_preserves_reference_regions() {
    let mut ui = WelcomeUi::start(&[
        RecentProject {
            path: PathBuf::from("/Users/mark/pet/weldability_fortran"),
            title: "weldability_fortran".into(),
            folder_count: None,
        },
        RecentProject {
            path: PathBuf::from("/work/weld.codeview"),
            title: "weld".into(),
            folder_count: Some(2),
        },
    ]);
    ui.cx.update(|cx| {
        let view = ui.view.read(cx);
        assert!(view.settings.is_none());
        assert!(view.left_visible);
        assert!(view.error.is_none());
        assert_ne!(
            view.canvas.read(cx).status(),
            codeview_canvas::CanvasStatus::Ready
        );
    });

    ui.frame(|_, window| {
        let navigation = window.find("navigation-open-folder");
        let recent = window.find("welcome-recent-open:/work/weld.codeview");
        assert!(navigation.visible());
        assert!(recent.visible());
        let navigation = navigation.bounds();
        let recent = recent.bounds();
        assert!(recent.left() > navigation.right());
        assert!(recent.bottom() <= px(510.));
    });
}
