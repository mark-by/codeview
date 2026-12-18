use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use codeview_model::RootId;
use codeview_persistence::{
    AppDirectories, RecentWorkspace, WorkspaceRoot, WorkspaceSettings, WorkspaceStore,
};
use gpui_kit::assets::AllAssets;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, HeadlessAppContext, NoopTextSystem, px, size};

use crate::app::test_support::open_headless_window;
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
    directories: AppDirectories,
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
        cx.update(|cx| {
            gpui_kit::init(cx);
            install_theme(cx);
            bind_keys(cx);
        });
        let (window, view) =
            open_headless_window(&mut cx, size(px(800.), px(510.)), |window, cx| {
                cx.new(|cx| CodeView::new((window, cx), directories.clone(), None))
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
            directories,
            _storage: storage,
        }
    }

    fn store(&self) -> WorkspaceStore {
        WorkspaceStore::open(&self.directories).expect("хранилище сценария Welcome")
    }

    fn mark_root_open(&mut self, path: PathBuf) {
        let primary = path.parent().expect("родитель дополнительного корня");
        let mut settings = WorkspaceSettings::new(
            WorkspaceRoot::new(RootId::new(), primary.to_path_buf())
                .expect("основной корень сценария"),
        );
        settings
            .add_root(WorkspaceRoot::new(RootId::new(), path).expect("дополнительный корень"))
            .expect("добавить открытый корень сценария");
        self.cx.update(|cx| {
            self.view.update(cx, |view, cx| {
                view.settings = Some(settings);
                cx.notify();
            });
        });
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
fn welcome_confirms_folder_removal_and_preserves_source_files() {
    // Arrange: закрытая папка имеет Recent-запись, исходник и локальные настройки.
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
    let settings = WorkspaceSettings::new(
        WorkspaceRoot::new(RootId::new(), path.clone()).expect("корень локальных настроек"),
    );
    ui.store().save(&settings).expect("локальные настройки");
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

    // Act: пользователь выбирает удаление папки, но ещё не подтверждает его.
    ui.click(menu_id.clone());
    ui.click_menu_item("Remove from recent projects");

    // Assert: до подтверждения Recent, настройки и исходник остаются без изменений.
    ui.cx.update(|cx| {
        assert_eq!(ui.view.read(cx).recent_projects.len(), 1);
    });
    assert!(
        ui.store()
            .load_project_tree(&path)
            .expect("project tree до Remove")
            .is_some()
    );
    ui.frame(|_, window| {
        assert!(window.find_by_label("Remove").visible());
    });

    ui.click_menu_item("Cancel");
    ui.frame(|_, window| {
        assert!(window.try_find_by_label("Remove").is_none());
    });
    assert!(ui.store().load_project_tree(&path).unwrap().is_some());

    // Act: пользователь подтверждает удаление локальных данных папки.
    ui.click(menu_id);
    ui.click_menu_item("Remove from recent projects");
    ui.click_menu_item("Remove");

    // Assert: Recent и локальные настройки удалены, исходный файл сохранён.
    ui.cx.update(|cx| {
        assert_eq!(ui.view.read(cx).recent_projects, Vec::new());
    });
    assert!(
        ui.store()
            .load_project_tree(&path)
            .expect("project tree после Remove")
            .is_none()
    );
    assert!(path.join("main.rs").exists());
}

#[test]
fn welcome_does_not_offer_folder_removal_for_an_open_root() {
    // Arrange: Recent содержит папку, которая уже входит в открытые корни.
    let project = tempfile::tempdir().expect("открытый recent project");
    let entry = RecentProject {
        path: project.path().to_path_buf(),
        title: project
            .path()
            .file_name()
            .expect("имя открытого recent project")
            .to_string_lossy()
            .into_owned(),
        folder_count: None,
    };
    let mut ui = WelcomeUi::start(std::slice::from_ref(&entry));
    ui.mark_root_open(entry.path.clone());

    // Act: команда запрошена для открытого корня.
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            ui.view.update(cx, |view, cx| {
                view.request_recent_removal(&entry, (window, cx));
            });
            assert!(!window.has_active_dialog(cx));
        })
        .expect("запрет удаления открытого корня");
    ui.cx.run_until_parked();

    // Assert: диалог не открыт, Recent-запись сохранена.
    ui.cx.update(|cx| {
        assert_eq!(ui.view.read(cx).recent_projects, vec![entry]);
    });
}

#[test]
fn welcome_rechecks_open_roots_when_folder_removal_is_confirmed() {
    // Arrange: диалог открыт для закрытой папки.
    let project = tempfile::tempdir().expect("recent project для повторной проверки");
    let entry = RecentProject {
        path: project.path().to_path_buf(),
        title: project
            .path()
            .file_name()
            .expect("имя recent project для повторной проверки")
            .to_string_lossy()
            .into_owned(),
        folder_count: None,
    };
    let key = entry.path.to_string_lossy().into_owned();
    let mut ui = WelcomeUi::start(std::slice::from_ref(&entry));
    ui.click(format!("welcome-recent-menu:{key}"));
    ui.click_menu_item("Remove from recent projects");
    ui.mark_root_open(entry.path.clone());

    // Act: папка стала открытым корнем до подтверждения Remove.
    ui.click_menu_item("Remove");

    // Assert: повторная проверка сохраняет Recent-запись.
    ui.cx.update(|cx| {
        assert_eq!(ui.view.read(cx).recent_projects, vec![entry]);
    });
}

#[test]
fn welcome_forgets_workspace_file_without_confirmation_or_project_deletion() {
    // Arrange: workspace-файл и независимая папка с локальной project database.
    let workspace = tempfile::tempdir().expect("каталог workspace-файла");
    let path = workspace.path().join("Weld.codeview");
    let source = "{\"version\":1}\n";
    std::fs::write(&path, source).expect("workspace-файл");
    let local_project = tempfile::tempdir().expect("проект с локальными настройками");
    let settings = WorkspaceSettings::new(
        WorkspaceRoot::new(RootId::new(), local_project.path().to_path_buf())
            .expect("корень независимого проекта"),
    );
    let entry = RecentProject {
        path: path.clone(),
        title: "Weld".into(),
        folder_count: Some(1),
    };
    let key = path.to_string_lossy().into_owned();
    let mut ui = WelcomeUi::start(&[entry]);
    ui.store()
        .save(&settings)
        .expect("настройки независимого проекта");

    // Act: пользователь удаляет workspace-файл из Recent без диалога.
    ui.click(format!("welcome-recent-menu:{key}"));
    ui.click_menu_item("Remove from recent projects");

    // Assert: Recent-запись удалена, workspace-файл и project database сохранены.
    ui.cx.update(|cx| {
        assert_eq!(ui.view.read(cx).recent_projects, Vec::new());
    });
    ui.frame(|_, window| {
        assert!(window.try_find_by_label("Remove").is_none());
    });
    assert!(
        ui.store()
            .load_project_tree(local_project.path())
            .expect("project tree независимого проекта")
            .is_some()
    );
    assert_eq!(
        std::fs::read_to_string(path).expect("workspace-файл"),
        source
    );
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
        // Название и путь занимают две строки.
        assert!(recent.size.height >= px(48.));
        assert!(recent.bottom() <= px(510.));
    });
}
