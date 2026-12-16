use std::{fs, sync::Arc};

use codeview_canvas::CanvasStatus;
use codeview_commands::{CommandId, CommandOrigin, CommandScope, DispatchContext, HumanOrigin};
use codeview_graph::FolderId;
use codeview_lsp::{Language, QueryKind, ServerState};
use codeview_model::{ByteOffset, FileId};
use codeview_persistence::AppDirectories;
use gpui_kit::{Context, Window};
use tempfile::TempDir;

use super::Ui;
use crate::app::{
    CodeView,
    commands::{ContextAction, ContextTarget},
    lsp_workspace::LspWorkspace,
    shell::NavigationSection,
    tests::lsp_workflow::fake_client,
};

const LIB: &str = "src/lib.rs";
const MAIN: &str = "main.rs";
const SOURCE: &str = "fn one() {}\n";

struct Project {
    ui: Ui,
    root: TempDir,
    storage: TempDir,
    lib: FileId,
    main: FileId,
    src: FolderId,
}

impl Project {
    fn open() -> anyhow::Result<Self> {
        let root = tempfile::tempdir()?;
        let storage = tempfile::tempdir()?;
        fs::create_dir(root.path().join("src"))?;
        fs::write(root.path().join(LIB), SOURCE)?;
        fs::write(root.path().join(MAIN), "fn main() {}\n")?;
        let dirs = AppDirectories::from_roots(
            &storage.path().join("support"),
            &storage.path().join("cache"),
        );
        let mut ui = Ui::start(dirs, Some(root.path()));
        ui.wait_for(|view, cx| {
            let ready = view.canvas.read(cx).status() == CanvasStatus::Ready;
            let status = view.snapshot.as_ref().map(|s| s.status());
            ready
                && view.documents.len() == 2
                && status.is_some_and(codeview_workspace::WorkspaceStatus::is_terminal)
        });
        let id = ui.frame(|view, _, _| view.snapshot.as_ref().unwrap().root().id());
        Ok(Self {
            ui,
            root,
            storage,
            lib: FileId::new(id, LIB.parse()?),
            main: FileId::new(id, MAIN.parse()?),
            src: FolderId::new(id, "src".parse()?),
        })
    }

    fn update(&mut self, f: impl FnOnce(&mut CodeView, &mut Window, &mut Context<'_, CodeView>)) {
        self.ui
            .cx
            .update_window(self.ui.window, |_, window, cx| {
                self.ui.view.update(cx, |view, cx| f(view, window, cx));
            })
            .expect("окно проекта");
        self.ui.cx.run_until_parked();
    }

    fn action(&mut self, target: &ContextTarget, title: &str) -> ContextAction {
        self.ui.frame(|view, _, cx| {
            view.context_actions(target, cx)
                .into_iter()
                .find(|item| item.title() == title)
                .unwrap_or_else(|| panic!("нет действия {title}"))
        })
    }

    fn run(&mut self, target: &ContextTarget, title: &str) {
        let action = self.action(target, title);
        assert_eq!(action.disabled_reason(), None, "{title}");
        self.update(|view, window, cx| action.dispatch(view, (window, cx)));
    }

    fn palette(&mut self, id: &str) {
        let id = CommandId::new(id).unwrap();
        self.update(|view, window, cx| view.dispatch_id(&id, (HumanOrigin::Palette, window, cx)));
    }

    fn hidden(&mut self, path: &str) -> bool {
        self.ui.frame(|view, _, _| view.files.is_path_hidden(path))
    }
}

#[test]
fn file_note_dialog_keeps_the_clicked_target_and_does_not_change_the_source() -> anyhow::Result<()>
{
    let mut project = Project::open()?;
    project.run(&ContextTarget::File(project.main.clone()), "Focus file");
    project.run(&ContextTarget::File(project.lib.clone()), "Add note…");
    project.ui.click("note-save");
    let id = project.ui.frame(|view, _, _| {
        let note = view.settings.as_ref().unwrap().notes().first().unwrap();
        assert_eq!(note.source(), &codeview_persistence::NoteSource::Human);
        assert_eq!(
            view.note_links(note.id())
                .first()
                .unwrap()
                .target
                .as_ref()
                .unwrap()
                .file(),
            &project.lib
        );
        note.id()
    });
    project.ui.click(&format!("note-link-button-{id}-0"));
    project.ui.frame(|view, _, cx| {
        let selection = view.canvas.read(cx).state().selection();
        assert_eq!(
            selection.selected_files().collect::<Vec<_>>(),
            [&project.lib],
            "Переход по ссылке: {:?}",
            view.error
        );
    });
    project.ui.click("notes-close");
    project.ui.frame(|view, _, _| assert!(!view.notes.open));
    assert_eq!(fs::read_to_string(project.root.path().join(LIB))?, SOURCE);
    Ok(())
}

#[test]
fn exclude_folder_waits_for_apply_and_keeps_source_files() -> anyhow::Result<()> {
    let mut project = Project::open()?;
    project.run(
        &ContextTarget::Folder(project.src.clone()),
        "Exclude from index…",
    );
    project
        .ui
        .frame(|view, _, _| assert!(view.documents.contains_key(&project.lib)));
    project.ui.press(&["escape"]);
    assert!(!project.hidden("src"));
    project.run(
        &ContextTarget::Folder(project.src.clone()),
        "Exclude from index…",
    );
    project.ui.click("indexing-apply");
    project.ui.wait_for(|view, _| {
        view.documents.contains_key(&project.main) && !view.documents.contains_key(&project.lib)
    });
    assert_eq!(fs::read_to_string(project.root.path().join(LIB))?, SOURCE);
    Ok(())
}

#[test]
fn command_focus_uses_clicked_file_instead_of_selection() -> anyhow::Result<()> {
    // Arrange: меню открыто на lib.rs, но выделен main.rs.
    let mut project = Project::open()?;
    project.run(&ContextTarget::File(project.main.clone()), "Focus file");
    let selected = project.ui.frame(|view, _, cx| view.selected_file(cx));
    assert_eq!(selected.as_ref(), Some(&project.main));

    // Act: выбираем переход из меню файла библиотеки.
    project.run(&ContextTarget::File(project.lib.clone()), "Focus file");

    // Assert: камера и выделение больше не привязаны к main.rs.
    project.ui.frame(|view, _, cx| {
        assert_eq!(view.selected_file(cx).as_ref(), Some(&project.lib));
        assert!(!view.canvas.read(cx).is_fitted());
    });
    project.run(&ContextTarget::Background, "Fit project");
    project.ui.frame(|view, _, cx| {
        let canvas = view.canvas.read(cx);
        assert!(canvas.is_fitted());
        assert!(!canvas.state().selection().has_selection());
    });
    Ok(())
}

#[test]
fn command_hide_and_show_restore_only_the_hidden_card() -> anyhow::Result<()> {
    // Arrange: путь в меню отличается от выделенного файла.
    let mut project = Project::open()?;
    project.run(&ContextTarget::File(project.main.clone()), "Focus file");
    let target = ContextTarget::File(project.lib.clone());
    let focus = project.action(&target, "Focus file");
    assert_eq!(focus.disabled_reason(), None);

    // Act: скрываем файл и вызываем переход из ранее открытого меню.
    project.run(&target, "Hide file");
    project.update(|view, window, cx| focus.dispatch(view, (window, cx)));

    // Assert: скрытый путь недоступен до восстановления графа.
    let blocked = project.action(&target, "Focus file");
    assert!(blocked.disabled_reason().is_some());
    project.ui.frame(|view, _, cx| {
        assert_eq!(view.error.as_deref(), blocked.disabled_reason());
        assert!(view.canvas.read(cx).code_card(&project.lib).is_none());
        assert!(view.canvas.read(cx).code_card(&project.main).is_some());
    });
    project.run(&ContextTarget::Background, "Show all files");
    project.ui.frame(|view, _, cx| {
        assert!(view.canvas.read(cx).code_card(&project.lib).is_some());
        assert!(!view.files.has_hidden_paths());
    });
    Ok(())
}

#[test]
fn command_folder_menu_and_palette_share_expansion_and_selection() -> anyhow::Result<()> {
    // Arrange: переходим к папке через меню.
    let mut project = Project::open()?;
    let target = ContextTarget::Folder(project.src.clone());
    project.run(&target, "Focus folder");
    project.ui.frame(|view, _, cx| {
        let selection = view.canvas.read(cx).state().selection();
        assert_eq!(selection.selected_folders().next(), Some(&project.src));
    });

    // Act: сворачиваем папку из палитры и раскрываем через меню.
    project.palette("folder.toggle");
    project.ui.frame(|view, _, cx| {
        let expansion = view.canvas.read(cx).state().expansion();
        assert!(!expansion.is_expanded(&project.src));
    });
    project.run(&target, "Expand folder");

    // Assert: карточка вернулась, а скрытие папки делает раскрытие недоступным.
    project.ui.frame(|view, _, cx| {
        assert!(view.canvas.read(cx).code_card(&project.lib).is_some());
    });
    project.run(&target, "Hide folder");
    let blocked = project.action(&target, "Focus folder");
    assert!(blocked.disabled_reason().is_some());
    assert!(project.hidden(LIB));
    Ok(())
}

#[test]
fn command_from_previous_root_cannot_hide_the_same_relative_path() -> anyhow::Result<()> {
    // Arrange: в двух корнях есть main.rs.
    let mut project = Project::open()?;
    let hide = project.action(&ContextTarget::File(project.main.clone()), "Hide file");
    assert_eq!(hide.disabled_reason(), None);
    let next = tempfile::tempdir()?;
    fs::write(next.path().join(MAIN), "fn main() {}\n")?;
    project.update(|view, window, cx| view.switch_project((next.path().to_owned(), window), cx));
    project.ui.wait_for(|view, cx| {
        let current = view.documents.keys().next().map(FileId::root);
        let ready = view.canvas.read(cx).status() == CanvasStatus::Ready;
        ready && view.documents.len() == 1 && current != Some(project.main.root())
    });

    // Act: вызываем сохранённое действие первого проекта.
    project.update(|view, window, cx| hide.dispatch(view, (window, cx)));

    // Assert: новый проект не изменился и не получил ошибку прежнего.
    project.ui.frame(|view, _, _| {
        assert!(!view.files.is_path_hidden(MAIN));
        assert!(view.error.is_none());
    });
    Ok(())
}

#[test]
fn save_view_is_available_on_the_canvas_and_in_the_palette() -> anyhow::Result<()> {
    let mut project = Project::open()?;
    let action = project.action(&ContextTarget::Background, "Save view…");
    let id = CommandId::new("canvas.save_view")?;

    assert_eq!(action.disabled_reason(), None);
    project.ui.frame(|view, _, cx| {
        let human = view.command_context(HumanOrigin::Palette);
        assert!(view.command_enabled(&id, (&human, cx)));
    });
    Ok(())
}

#[test]
fn mcp_cannot_save_a_view_with_a_workspace() -> anyhow::Result<()> {
    let mut project = Project::open()?;
    let id = CommandId::new("canvas.save_view")?;

    project.ui.frame(|view, _, _| {
        let human = view.command_context(HumanOrigin::Palette);
        let mcp = DispatchContext::new(CommandOrigin::Mcp)
            .with_workspace(*human.workspace().unwrap())
            .with_scope(CommandScope::Background);
        let registry = view.commands.as_ref().unwrap();
        assert!(matches!(
            registry.dispatch(&id, &mcp),
            Err(codeview_commands::DispatchError::OriginDenied { .. })
        ));
    });
    Ok(())
}

#[test]
fn command_hide_is_human_only_even_with_a_valid_file() -> anyhow::Result<()> {
    // Arrange: файл выделен, область и ревизия соответствуют вызову человека.
    let mut project = Project::open()?;
    let id = CommandId::new("file.hide")?;
    project.run(&ContextTarget::File(project.main.clone()), "Focus file");
    project.ui.frame(|view, _, cx| {
        let human = view.command_context(HumanOrigin::Palette);
        assert!(view.command_enabled(&id, (&human, cx)));
        let mcp = DispatchContext::new(CommandOrigin::Mcp)
            .with_workspace(*human.workspace().unwrap())
            .with_scope(CommandScope::File);

        // Act: проверяем доступность и вызываем команду от MCP.
        let allowed = view.command_enabled(&id, (&mcp, cx));
        let registry = view.commands.as_ref().unwrap();
        assert!(registry.is_enabled(&id, &mcp).unwrap());
        let result = registry.dispatch(&id, &mcp);

        // Assert: приложение и реестр одинаково отказывают MCP.
        assert!(matches!(
            result,
            Err(codeview_commands::DispatchError::OriginDenied { .. })
        ));
        assert!(!allowed);
    });
    project.palette("file.hide");
    assert!(project.hidden(MAIN));
    Ok(())
}

#[test]
fn command_callers_selects_the_declaration_and_restores_the_answer() -> anyhow::Result<()> {
    // Arrange: сервер возвращает связи функции one, фильтр входящих вызовов выключен.
    let mut project = Project::open()?;
    let external = project.storage.path().join("external.rs");
    fs::write(&external, "fn external() {}\n")?;
    let client = fake_client("full", &external);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let root = project.root.path().to_owned();
    let workspace = LspWorkspace::with_client(project.lib.root(), root, client);
    let lsp = Arc::new(runtime.block_on(workspace)?);
    project.update(|view, _, _| {
        view.lsp = Some(Arc::clone(&lsp));
        view.servers.insert(Language::Rust, ServerState::Running);
        view.symbols.set_kind_enabled(QueryKind::Callers, false);
    });
    let offset = ByteOffset::new(3);
    let target = ContextTarget::Symbol {
        file: project.lib.clone(),
        offset,
    };
    let ancestors = project.action(&target, "Show ancestors");
    assert!(ancestors.disabled_reason().is_some());
    project.update(|view, window, cx| ancestors.dispatch(view, (window, cx)));
    let selected = project
        .ui
        .frame(|v, _, _| v.symbols.state().selection().symbols().len());
    assert_eq!(selected, 0);

    // Act: запрашиваем входящие вызовы через меню объявления.
    project.run(&target, "Show callers");
    project.ui.wait_for(|view, _| !view.symbols.is_loading());

    // Assert: виден ответ для выбранной позиции, палитра восстанавливает его после отключения.
    let (answer, revision) = project.ui.frame(|view, _, _| {
        assert_eq!(view.navigation, NavigationSection::Symbols);
        let overlay = view.symbols.state().overlay();
        let answer = overlay
            .visible_answers()
            .find(|a| a.kind() == QueryKind::Callers)
            .unwrap();
        assert_eq!(answer.symbol().id().file(), &project.lib);
        assert_eq!(answer.symbol().offset(), offset);
        assert_eq!(answer.state(), &codeview_symbols::AnswerState::Success);
        let revision = view.snapshot.as_ref().unwrap().root_revision();
        (answer.query_id(), revision)
    });
    project.update(|view, _, _| assert!(view.symbols.set_answer_enabled(answer, false)));
    project.palette("symbol.callers");
    project.ui.frame(|view, _, _| {
        let overlay = view.symbols.state().overlay();
        assert!(overlay.visible_answers().any(|a| a.query_id() == answer));
    });
    runtime.block_on(async {
        let document = lsp
            .prepare_document((project.lib.clone(), Arc::from(SOURCE)), revision)
            .await?;
        document.session().close(&project.lib).await?;
        lsp.shutdown(Language::Rust).await?;
        anyhow::Ok(())
    })?;
    Ok(())
}
