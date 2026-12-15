use std::{fs, sync::Arc};

use codeview_canvas::CanvasStatus;
use codeview_lsp::{Language, QueryKind};
use codeview_model::{ByteOffset, SourceLocation};
use codeview_persistence::AppDirectories;
use gpui_kit::{
    InputEvent as _, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point, px,
    test::TestWindowExt as _,
};

use super::Ui;
use crate::{lsp_workspace::LspWorkspace, tests::lsp_workflow::fake_client};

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

fn check_unopened_caller(
    (name, source): (&str, &str),
    (caller_name, caller): (&str, &str),
) -> anyhow::Result<()> {
    // Arrange: в проекте нет конфигурации, пользователь ещё не открывал main.
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    fs::write(project.path().join(name), source)?;
    fs::write(project.path().join(caller_name), caller)?;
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
        crate::symbol_targets::SymbolTarget::declaration((file, source), card.source(), block)
            .expect("цель выбора")
    });

    // Act: первым выбираем объявление, а не место вызова.
    ui.cx.update_window(ui.window, |_, _, cx| {
        ui.view
            .update(cx, |view, cx| view.select_symbol(target, false, cx));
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
    let text =
        "fn one() {}\nimpl Editor {\n    fn edit(&self) {\n        one(); one();\n    }\n}\n";
    fs::write(project.path().join("editor.rs"), text)?;
    let external = storage.path().join("external.rs");
    fs::write(&external, "fn external() {}\n")?;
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
    let offset = text.find("edit(").expect("имя метода");
    // Act: кликаем по свободному месту справа от вызова в теле метода.
    let body = ByteOffset::new(u32::try_from(text.find("one();").expect("вызов"))?);
    let position = ui.frame(|view, window, cx| {
        assert!(window.try_find(LOADER).is_none());
        let canvas = view.canvas.read(cx);
        let card = canvas.code_card(&file).expect("карточка");
        let row = card.at(body).expect("строка вызова");
        let select = window.find("canvas-tool-select").bounds();
        let top = select.bottom() + window.rem_size() * 1.25 - px(canvas.visible_bounds().height());
        point(select.center().x, top + px(row.center().y()))
    });
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.dispatch_event(
            MouseMoveEvent {
                position,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        window.dispatch_event(
            MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    })?;
    ui.frame(|_, window, _| {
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
    ui.frame(|view, window, cx| {
        assert!(window.try_find(LOADER).is_none());
        let state = view.symbols.state();
        let symbol = state.selection().symbols().first().expect("выбор");
        assert_eq!(symbol.id().path(), ["Editor", "edit"]);
        assert_eq!(symbol.offset().get() as usize, offset);
        assert!(state.overlay().navigation_targets().any(|target| {
            target.kind() == QueryKind::Definition
                && matches!(target.location().location(), SourceLocation::Workspace(loc)
                    if loc.file() == &file && loc.range().start().get() == 3)
        }));
        let links = view.symbol_anchors.link_offsets();
        let declaration = 3;
        let first = body.get();
        let second = u32::try_from(text.rfind("one();").expect("второй вызов")).expect("смещение");
        assert!(links.contains(&(first, declaration)));
        assert!(links.contains(&(second, declaration)));
        assert!(!view.render_symbol_layer(window, cx).is_empty());
    });
    // Завершение инвентаризации повторно публикует ту же ревизию после клика.
    let snapshot = ui.frame(|view, _, _| view.snapshot.clone().expect("снимок проекта"));
    let prepared = crate::runtime::prepare_snapshot(&snapshot)?;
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
    ui.press(&["escape"]);
    ui.frame(|view, _, _| {
        assert!(view.symbols.state().selection().symbols().is_empty());
        assert!(view.symbols.state().overlay().answers().is_empty());
        assert!(view.symbol_anchors.link_offsets().is_empty());
    });
    runtime.block_on(async {
        let document = lsp
            .prepare_document(file.clone(), Arc::from(text), revision)
            .await?;
        document.session().close(&file).await?;
        lsp.shutdown(Language::Rust).await?;
        anyhow::Ok(())
    })?;
    Ok(())
}
