use std::{fs, sync::Arc};

use codeview_canvas::CanvasStatus;
use codeview_lsp::{Language, QueryKind};
use codeview_model::{ByteOffset, SourceLocation};
use codeview_persistence::AppDirectories;
use gpui_kit::{
    MouseButton, point, px,
    test::{TestEventExt as _, TestWindowExt as _},
};

use super::Ui;
use crate::app::{
    commands::ContextTarget, lsp_workspace::LspWorkspace, tests::lsp_workflow::fake_client,
};

mod diff_edges;
mod servers;

const EDITOR: &str = "fn one() {}\nimpl Editor {\n    fn edit(&self) {\n        one(); one();\n    }\n}\nstruct Editor;\n";
const LOADER: &str = "symbol-search-progress";

#[test]
#[ignore = "Нужен typescript-language-server"]
fn javascript_declaration_links_to_unopened_caller() -> anyhow::Result<()> {
    check_unopened_caller(("lib.js", JS_FUNCTION), ("main.js", JS_CALL))
}

#[test]
#[ignore = "Нужен typescript-language-server"]
fn typescript_declaration_links_to_unopened_caller() -> anyhow::Result<()> {
    check_unopened_caller(("lib.ts", JS_FUNCTION), ("main.ts", JS_CALL))
}

#[test]
#[ignore = "Нужен typescript-language-server"]
fn typescript_declaration_links_to_unopened_caller_in_javascript() -> anyhow::Result<()> {
    check_unopened_caller(("lib.ts", JS_FUNCTION), ("main.js", JS_CALL))
}

#[test]
#[ignore = "Нужен typescript-language-server"]
fn typescript_declaration_links_to_unopened_caller_in_tsx() -> anyhow::Result<()> {
    check_unopened_caller(
        ("lib.ts", JS_FUNCTION),
        (
            "App.tsx",
            "import { helper } from './lib';\nexport function App() { return <div>{helper()}</div>; }\n",
        ),
    )
}

#[test]
#[ignore = "Нужен typescript-language-server"]
fn javascript_module_links_to_unopened_caller() -> anyhow::Result<()> {
    check_unopened_caller(
        ("lib.mjs", JS_FUNCTION),
        (
            "main.mjs",
            "import { helper } from './lib.mjs';\nhelper();\n",
        ),
    )
}

#[test]
#[ignore = "Нужен языковой сервер Python"]
fn python_declaration_links_to_unopened_caller() -> anyhow::Result<()> {
    check_unopened_caller(
        ("lib.py", "def helper():\n    return 17\n"),
        (
            "main.py",
            "import lib\n\ndef run():\n    return lib.helper()\n",
        ),
    )
}

const JS_FUNCTION: &str = "export function helper() {\n    return 17;\n}\n";
const JS_CALL: &str =
    "import { helper } from './lib';\nfunction run() {\n    return helper();\n}\n";

fn open_project(project: &tempfile::TempDir, storage: &tempfile::TempDir) -> Ui {
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, cx| {
        view.canvas.read(cx).status() == CanvasStatus::Ready
            && view
                .snapshot
                .as_ref()
                .is_some_and(|s| s.status().is_terminal())
    });
    ui
}

fn check_unopened_caller(
    (name, source): (&str, &str),
    (caller_name, caller): (&str, &str),
) -> anyhow::Result<()> {
    // Arrange: в проекте нет конфигурации, пользователь ещё не открывал main.
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    fs::write(project.path().join(name), source)?;
    fs::write(project.path().join(caller_name), caller)?;
    let mut ui = open_project(&project, &storage);
    let offset = u32::try_from(source.find("helper").expect("объявление"))?;
    let call = u32::try_from(caller.rfind("helper").expect("вызов"))?;
    let target = ui.frame(|view, _, cx| {
        let file = view
            .documents
            .keys()
            .find(|f| f.path().as_str() == name)
            .expect("модуль");
        let card = view.canvas.read(cx).code_card(file).expect("карточка");
        let block = card
            .source()
            .declaration(ByteOffset::new(offset))
            .expect("блок функции");
        crate::app::symbol_targets::SymbolTarget::declaration((file, source), card.source(), block)
            .expect("цель выбора")
    });

    // Act: первым выбираем объявление, а не место вызова.
    ui.cx.update_window(ui.window, |_, _, cx| {
        ui.view
            .update(cx, |view, cx| view.select_symbol((target, false), cx));
    })?;
    ui.wait_for(|view, _| !view.symbols.is_loading());

    // Assert: нужна линия к вызову, одной ссылки на импорт недостаточно.
    ui.frame(|view, _, _| {
        assert!(view.symbol_error.is_none(), "{:?}", view.symbol_error);
        let overlay = view.symbols.state().overlay();
        assert!(
            overlay.navigation_targets().any(|target| {
                target.kind() == QueryKind::References
                    && matches!(target.location().location(), SourceLocation::Workspace(at)
                        if at.file().path().as_str() == caller_name && at.range().start().get() == call)
            }),
            "Нет ссылки на вызов в {caller_name}: {:?}",
            overlay.answers().iter().map(|a| (a.kind(), a.state(), a.locations())).collect::<Vec<_>>()
        );
        let links = view.symbol_anchors.link_offsets();
        assert!(
            links.contains(&(offset, call)),
            "Линии: {links:?}, ожидали {offset} → {call} в {caller_name}"
        );
    });
    Ok(())
}

#[test]
fn nested_method_click_routes_answers_and_escape_clears_the_layer() -> anyhow::Result<()> {
    // Arrange: сервер возвращает определение one на первой строке и внешний адрес.
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let text = EDITOR;
    fs::write(project.path().join("editor.rs"), text)?;
    let external = storage.path().join("external.rs");
    fs::write(&external, "fn external() {}\n")?;
    let mut ui = open_project(&project, &storage);
    let (file, revision) = ui.frame(|view, _, _| {
        let file = view.documents.keys().next().expect("editor.rs").clone();
        let revision = view.snapshot.as_ref().expect("снимок").root_revision();
        (file, revision)
    });
    let root = file.root();
    let client = fake_client("nested-calls", &external);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let workspace = runtime.block_on(LspWorkspace::with_client(
        root,
        project.path().to_owned(),
        client,
    ))?;
    let lsp = Arc::new(workspace);
    ui.cx.update_window(ui.window, |_, _, cx| {
        ui.view
            .update(cx, |view, _| view.lsp = Some(Arc::clone(&lsp)));
    })?;
    let offset = u32::try_from(text.find("edit(").expect("имя метода"))?;
    let target = ui.frame(|view, _, cx| {
        let card = view.canvas.read(cx).code_card(&file).expect("карточка");
        let block = card
            .source()
            .declaration(ByteOffset::new(offset))
            .expect("объявление метода");
        crate::app::symbol_targets::SymbolTarget::declaration((&file, text), card.source(), block)
            .expect("цель метода")
    });
    let body = check_method_click(&mut ui, &target, &file)?;
    check_answer_details(&mut ui, body)?;
    let definition_camera = check_navigation(&mut ui, &target, &file)?;
    check_modal_navigation(&mut ui, &target, definition_camera)?;
    check_method_menu(&mut ui, &target, &file)?;
    // Act: выбираем тип из меню и переходим к реализации.
    let type_offset = ByteOffset::new(u32::try_from(text.rfind("Editor").expect("тип"))?);
    let editor = ContextTarget::Symbol {
        file: file.clone(),
        offset: type_offset,
    };
    dispatch_symbol(&mut ui, &editor, "Show implementations")?;
    ui.wait_for(|view, _| !view.symbols.is_loading());
    ui.click("symbol-card:Implementation:editor.rs:3");
    ui.frame(|view, window, cx| {
        // Assert: переход совпадает с определением one, а ответы относятся только к типу.
        let canvas = view.canvas.read(cx);
        assert!(canvas.has_navigation_highlight());
        assert_eq!(*canvas.state().camera(), definition_camera);
        assert!(window.try_find("symbol-card-status:Callers").is_none());
        assert!(
            view.symbols
                .state()
                .overlay()
                .answers()
                .iter()
                .all(|a| a.symbol().offset() == type_offset)
        );
    });
    dispatch_symbol(&mut ui, &editor, "Clear selection")?;
    ui.frame(|view, window, cx| {
        assert!(window.try_find("symbol-card").is_none());
        assert!(!view.canvas.read(cx).has_navigation_highlight());
        assert_eq!(view.symbols.state().selection().symbols(), []);
        assert_eq!(view.symbols.state().overlay().answers(), []);
    });
    runtime.block_on(async {
        let document = lsp
            .prepare_document((file.clone(), Arc::from(text)), revision)
            .await?;
        document.session().close(&file).await?;
        lsp.shutdown(Language::Rust).await?;
        anyhow::Ok(())
    })?;
    Ok(())
}

fn answer_for(view: &crate::CodeView, kind: QueryKind) -> &codeview_symbols::SymbolAnswer {
    view.symbols
        .state()
        .overlay()
        .answers()
        .iter()
        .find(|answer| answer.kind() == kind)
        .expect("ответ группы")
}

fn dispatch_symbol(ui: &mut Ui, target: &ContextTarget, title: &str) -> anyhow::Result<()> {
    let action = ui.frame(|view, _, cx| {
        view.context_actions(target, cx)
            .into_iter()
            .find(|action| action.title() == title)
            .expect("команда символа")
    });
    assert_eq!(action.disabled_reason(), None, "{title}");
    ui.cx.update_window(ui.window, |_, window, cx| {
        ui.view
            .update(cx, |view, cx| action.dispatch(view, (window, cx)));
    })?;
    Ok(())
}

#[tokio::test]
async fn late_reference_answer_cannot_replace_the_new_selection() -> anyhow::Result<()> {
    use crate::app::symbols::{SymbolClass, SymbolController};
    use codeview_model::{FileId, RootId, RootRevision, SymbolId};
    use codeview_symbols::{AnswerReceipt, QueryRevisions, SelectedSymbol, SelectionMode};

    // Arrange: сервер уже вернул ссылки, но UI ещё не получил ответ.
    let project = tempfile::tempdir()?;
    let root = RootId::new();
    let file = FileId::new(root, "lib.rs".parse()?);
    let storage = tempfile::tempdir()?;
    let client = fake_client("full", &storage.path().join("external.rs"));
    let workspace = LspWorkspace::with_client(root, project.path().to_owned(), client).await?;
    let revision = RootRevision::new(1);
    let text = Arc::from("fn one() { one(); }\n");
    let document = workspace
        .prepare_document((file.clone(), text), revision)
        .await?;
    let revisions = QueryRevisions::new(revision, document.revision());
    let id = SymbolId::new(file.clone(), vec!["one".to_owned()])?;
    let declaration = SelectedSymbol::new(id.clone(), ByteOffset::new(3));
    let call = SelectedSymbol::new(id, ByteOffset::new(11));
    let mut controller = SymbolController::default();
    controller.select(
        (declaration.clone(), SymbolClass::Function),
        SelectionMode::Replace,
    );
    let started = controller
        .begin_query((&declaration, QueryKind::References), revisions)
        .unwrap();
    let outcome = document
        .session()
        .query(started.query, &started.cancellation)
        .await;
    assert!(matches!(
        outcome.status(),
        codeview_lsp::QueryStatus::Success(_)
    ));

    // Act: до доставки ответа пользователь выбрал вызов вместо объявления.
    controller.select(
        (call.clone(), SymbolClass::Function),
        SelectionMode::Replace,
    );
    let receipt = controller.complete(&outcome);

    // Assert: старый ответ не попал в новый выбор с тем же именем.
    assert!(matches!(receipt, AnswerReceipt::Rejected(_)));
    assert_eq!(controller.state().selection().symbols(), [call]);
    assert_eq!(controller.state().overlay().answers(), []);
    document.session().close(&file).await?;
    workspace.shutdown(Language::Rust).await?;
    Ok(())
}

fn check_method_click(
    ui: &mut Ui,
    target: &crate::app::symbol_targets::SymbolTarget,
    file: &codeview_model::FileId,
) -> anyhow::Result<ByteOffset> {
    // Act: кликаем по свободному месту справа от вызова в теле метода.
    let body = ByteOffset::new(u32::try_from(EDITOR.find("one();").expect("вызов"))?);
    let position = ui.frame(|view, window, cx| {
        assert!(window.try_find(LOADER).is_none());
        let canvas = view.canvas.read(cx);
        let card = canvas.code_card(file).expect("карточка");
        let row = card.at(body).expect("строка вызова");
        let select = window.find("canvas-tool-select").bounds();
        let top = f32::from(window.rem_size()).mul_add(1.25, f32::from(select.bottom()))
            - canvas.visible_bounds().height();
        point(select.center().x, px(top + row.center().y()))
    });
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.pointer_move(position, None, cx);
        window.pointer_down(position, MouseButton::Left, cx);
        window.pointer_up(position, MouseButton::Left, cx);
    })?;
    ui.frame(|_, window, _| {
        assert_eq!(
            window.find("symbol-card-status:Definition").label(),
            Some("Loading")
        );
        let progress = window
            .try_find(LOADER)
            .expect("индикатор сразу после клика");
        let select = window.find("canvas-tool-select").bounds();
        assert!(progress.visible());
        assert!(progress.bounds().left() < select.left());
        assert!(progress.bounds().bottom() <= select.top());
    });
    ui.wait_for(|view, _| view.symbols.state().overlay().answers().len() == 4);

    // Assert: выбор остался на методе, а не перешёл на файл или внешний impl.
    let second = u32::try_from(EDITOR.rfind("one();").expect("второй вызов"))?;
    ui.frame(|view, window, cx| {
        assert!(window.try_find(LOADER).is_none());
        let state = view.symbols.state();
        let symbol = state.selection().symbols().first().expect("выбор");
        assert_eq!(symbol.id().path(), ["Editor", "edit"]);
        assert_eq!(symbol.offset(), target.offset());
        assert!(state.overlay().navigation_targets().any(|target| {
            target.kind() == QueryKind::Definition
                && matches!(target.location().location(), SourceLocation::Workspace(loc)
                    if loc.file() == file && loc.range().start().get() == 3)
        }));
        let links = view.symbol_anchors.link_offsets();
        let declaration = 3;
        let first = body.get();
        assert!(links.contains(&(first, declaration)));
        assert!(links.contains(&(second, declaration)));
        assert!(!view.render_symbol_layer(window, cx).is_empty());
    });

    // Act: скрываем и возвращаем только исходящие вызовы.
    for outgoing in [false, true] {
        ui.cx.update_window(ui.window, |_, _, cx| {
            ui.view.read(cx).canvas.clone().update(cx, |canvas, cx| {
                let mut filters = *canvas.state().filters().display();
                filters.set_outgoing(outgoing);
                canvas.set_display_filters(filters, cx);
            });
        })?;
        ui.frame(|view, _, cx| {
            // Assert: обе линии меняются вместе, выбранным остаётся метод edit.
            let links = view.symbol_anchors.link_offsets();
            for call in [body.get(), second] {
                assert_eq!(links.contains(&(call, 3)), outgoing);
            }
            let selected = view.symbols.current_symbol().expect("выбор метода");
            assert_eq!(selected.offset(), target.offset());
            let selection = view.canvas.read(cx).state().selection();
            assert!(selection.selected_symbols().eq([target.id()]));
        });
    }
    Ok(body)
}

fn check_answer_details(ui: &mut Ui, body: ByteOffset) -> anyhow::Result<()> {
    // Act: открываем места из карточки без переключения боковой панели.
    ui.click("symbol-card-details");
    ui.frame(|_, window, _| {
        assert!(window.find("symbol-details-dialog").visible());
        assert!(window.try_find("symbol-selection-summary").is_none());
    });
    ui.press(&["escape"]);
    ui.frame(|_, window, _| {
        assert!(window.try_find("symbol-details-dialog").is_none());
        assert!(window.find("symbol-card").visible());
    });

    // Act: отдельно проверяем ответы в боковой панели.
    ui.click("open-panel-switcher");
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.render_frame(cx);
        let point = window
            .within("popup-menu")
            .find_by_label("Symbols")
            .bounds()
            .center();
        window.pointer_down(point, MouseButton::Left, cx);
        window.pointer_up(point, MouseButton::Left, cx);
    })?;
    ui.cx.run_until_parked();
    ui.frame(|view, window, cx| {
        // Assert: singular forms и порядок групп не зависят от завершения запросов.
        assert_eq!(
            window.find("symbol-selection-summary").label(),
            Some("0 files | 1 symbol")
        );
        let group = |kind| {
            let answer = answer_for(view, kind);
            let id = format!("symbol-answer-filter:{}", answer.query_id().as_uuid());
            window.find(id)
        };
        let group_top = |kind| group(kind).bounds().top();
        let definition = group_top(QueryKind::Definition);
        let references = group_top(QueryKind::References);
        let incoming = group_top(QueryKind::Callers);
        let callees = group_top(QueryKind::Callees);
        assert!(definition < references);
        assert!(references < incoming);
        assert!(incoming < callees);
        assert_eq!(
            group(QueryKind::Callers).label(),
            Some("Callers · 1 location")
        );
        assert!(
            view.canvas
                .read(cx)
                .state()
                .selection()
                .selected_symbols()
                .next()
                .is_some()
        );
    });
    // Завершение инвентаризации повторно публикует ту же ревизию после клика.
    let snapshot = ui.frame(|view, _, _| view.snapshot.clone().expect("снимок проекта"));
    let prepared = crate::app::runtime::prepare_snapshot(&snapshot)?;
    ui.cx.update_window(ui.window, |_, _, cx| {
        ui.view
            .update(cx, |view, cx| view.apply_prepared(Ok(prepared), cx));
    })?;
    ui.cx.run_until_parked();
    ui.frame(|view, _, _| {
        assert_eq!(view.symbols.state().overlay().answers().len(), 4);
        assert!(
            view.symbol_anchors
                .link_offsets()
                .contains(&(body.get(), 3))
        );
    });
    ui.press(&["secondary--", "secondary--", "secondary--"]);
    ui.frame(|view, window, cx| {
        let canvas = view.canvas.read(cx);
        assert!(canvas.block_metrics(window, cx).1, "ожидалась миниатюра");
        let selected = view
            .symbols
            .state()
            .selection()
            .symbols()
            .first()
            .expect("выбор после отдаления");
        assert_eq!(selected.id().path(), ["Editor", "edit"]);
        assert!(!view.render_symbol_layer(window, cx).is_empty());
    });
    Ok(())
}

fn check_navigation(
    ui: &mut Ui,
    target: &crate::app::symbol_targets::SymbolTarget,
    file: &codeview_model::FileId,
) -> anyhow::Result<codeview_canvas::Camera> {
    // Act: закрываем только карточку, затем повторно открываем её тем же символом.
    let camera_before_close = ui.frame(|view, _, cx| *view.canvas.read(cx).state().camera());
    ui.cx.update_window(ui.window, |_, window, cx| {
        let card = window.find("symbol-card").bounds();
        let close = window.find("symbol-card-close").bounds();
        assert!(close.left() >= card.left() && close.right() <= card.right());
        for _ in 0..64 {
            if window.find("symbol-card-close").focused() == Some(true) {
                break;
            }
            window.press("tab", cx);
        }
        assert_eq!(window.find("symbol-card-close").focused(), Some(true));
        window.press("enter", cx);
    })?;
    ui.frame(|view, window, cx| {
        // Assert: закрытие сохраняет камеру, выбор, ответы и display filters.
        assert!(window.try_find("symbol-card").is_none());
        assert_eq!(view.canvas.read(cx).state().camera(), &camera_before_close);
        assert_eq!(view.symbols.state().selection().symbols().len(), 1);
        assert_eq!(view.symbols.state().overlay().answers().len(), 4);
        assert!(
            view.symbols
                .state()
                .overlay()
                .kind_enabled(QueryKind::Definition)
        );
    });
    ui.cx.update_window(ui.window, |_, _, cx| {
        ui.view.update(cx, |view, cx| {
            view.select_symbol((target.clone(), true), cx);
        });
    })?;
    let camera_before_navigation = ui.frame(|view, window, cx| {
        assert!(window.find("symbol-card").visible());
        let definition = window.find("symbol-card:Definition:editor.rs:3");
        assert!(definition.visible());
        assert_eq!(definition.label(), Some("editor.rs:1"));
        *view.canvas.read(cx).state().camera()
    });

    // Act: переходим по фактической строке Definition из карточки.
    ui.click("symbol-card:Definition:editor.rs:3");
    let (references, definition_camera) = ui.frame(|view, _, cx| {
        // Assert: переход использует существующий navigation seam и двигает камеру к файлу.
        assert_ne!(
            view.canvas.read(cx).state().camera(),
            &camera_before_navigation
        );
        let canvas = view.canvas.read(cx);
        assert!(canvas.has_navigation_highlight());
        assert!(canvas.state().selection().selected_files().eq([file]));
        assert!(
            canvas
                .state()
                .selection()
                .selected_symbols()
                .eq([target.id()])
        );
        let answer = answer_for(view, QueryKind::References);
        (
            format!(
                "symbol-location:{}:editor.rs:3",
                answer.query_id().as_uuid()
            ),
            *canvas.state().camera(),
        )
    });
    // Act: повторный переход из списка не требует нового выбора метода.
    ui.press(&["secondary--"]);
    ui.click(&references);
    ui.frame(|view, _, cx| {
        let canvas = view.canvas.read(cx);
        assert!(canvas.has_navigation_highlight());
        assert_eq!(*canvas.state().camera(), definition_camera);
        let selected = view.symbols.current_symbol().expect("выбор после перехода");
        assert_eq!(selected.offset(), target.offset());
    });
    Ok(definition_camera)
}

fn check_method_menu(
    ui: &mut Ui,
    target: &crate::app::symbol_targets::SymbolTarget,
    file: &codeview_model::FileId,
) -> anyhow::Result<()> {
    let method = ContextTarget::Symbol {
        file: file.clone(),
        offset: target.offset(),
    };
    for (title, kind) in [
        ("Show callers", QueryKind::Callers),
        ("Show callees", QueryKind::Callees),
        ("Show references", QueryKind::References),
        ("Show definition", QueryKind::Definition),
    ] {
        dispatch_symbol(ui, &method, title)?;
        ui.frame(|view, window, _| {
            let answers = view.symbols.state().overlay().answers();
            let requested = answers
                .iter()
                .find(|a| a.kind() == kind)
                .expect("ответ метода");
            let top = |answer: &codeview_symbols::SymbolAnswer| {
                let id = format!("symbol-answer-filter:{}", answer.query_id().as_uuid());
                window.find(id).bounds().top()
            };
            assert!(answers.iter().all(|other| top(requested) <= top(other)));
            assert_eq!(requested.symbol().offset(), target.offset());
            assert_eq!(
                window.find(format!("symbol-card-status:{kind:?}")).label(),
                Some(if kind == QueryKind::Definition {
                    "2 locations"
                } else {
                    "1 location"
                })
            );
        });
    }
    ui.press(&["escape"]);
    ui.frame(|view, _, _| {
        assert_eq!(view.symbols.state().selection().symbols(), []);
        assert_eq!(view.symbols.state().overlay().answers(), []);
        assert_eq!(view.symbol_anchors.link_offsets(), [] as [(u32, u32); 0]);
    });
    Ok(())
}

fn check_modal_navigation(
    ui: &mut Ui,
    target: &crate::app::symbol_targets::SymbolTarget,
    definition_camera: codeview_canvas::Camera,
) -> anyhow::Result<()> {
    const MODAL: &str = "symbol-details-dialog";
    const REFERENCE: &str = "Reference · editor.rs:1";

    // Arrange: возвращаем камеру к уменьшенному масштабу.
    ui.press(&["secondary--"]);
    ui.click("symbol-card-details");
    ui.frame(|_, window, _| {
        let dialog = window.within(MODAL);
        assert_eq!(
            dialog.find_by_label("Definition · editor.rs:1").selected(),
            Some(true)
        );
    });

    // Act: Down пропускает внешнее определение и выбирает ссылку.
    ui.press(&["down"]);
    ui.frame(|_, window, _| {
        assert_eq!(
            window.within(MODAL).find_by_label(REFERENCE).selected(),
            Some(true)
        );
    });
    ui.press(&["enter"]);

    // Assert: диалог закрылся, камера и подсветка совпадают с переходом по точной строке.
    let assert_revealed = |ui: &mut Ui| {
        ui.frame(|view, window, cx| {
            let canvas = view.canvas.read(cx);
            assert!(window.try_find(MODAL).is_none());
            assert_eq!(canvas.state().camera(), &definition_camera);
            assert!(canvas.has_navigation_highlight());
            assert!(
                canvas
                    .state()
                    .selection()
                    .selected_symbols()
                    .eq([target.id()])
            );
        });
    };
    assert_revealed(ui);

    // Act: нажимаем на строки исходника внутри следующего результата, а не на заголовок.
    ui.press(&["secondary--"]);
    ui.click("symbol-card-details");
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.render_frame(cx);
        let position = window
            .within(MODAL)
            .find_by_label(REFERENCE)
            .bounds()
            .center();
        window.pointer_down(position, MouseButton::Left, cx);
        window.pointer_up(position, MouseButton::Left, cx);
    })?;
    ui.cx.run_until_parked();
    assert_revealed(ui);
    Ok(())
}
