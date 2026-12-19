use std::{fs, path::Path, process::Command};

use codeview_persistence::AppDirectories;
use gpui_kit::test::TestWindowExt as _;

use super::Ui;
use crate::app::{git_lines::Repository, git_lines::history::Revision, history::HistoryAction};

fn inspect(root: &Path, args: &[&str]) -> Vec<u8> {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success());
    output.stdout
}

fn request(ui: &mut Ui, action: HistoryAction) {
    ui.cx.update(|cx| {
        ui.view
            .update(cx, |view, cx| view.history_action(action, cx));
    });
    ui.wait_for(|view, _| !view.history.busy);
    ui.frame(|view, _, _| assert_eq!(view.history.error, None));
}

fn search(ui: &mut Ui, picker: &str, query: &str) -> anyhow::Result<()> {
    ui.click("git-diff-base");
    ui.click(picker);
    ui.cx.update_window(ui.window, |_, window, cx| {
        window.click("git-revision-search", cx);
        window.input(query, cx);
    })?;
    ui.wait_for(|view, _| !view.history.busy);
    Ok(())
}

#[test]
#[ignore = "Нужен gopls"]
fn split_resolves_working_left_and_committed_right_to_their_own_offsets() -> anyhow::Result<()> {
    use crate::app::symbol_targets::line_tokens;
    use codeview_canvas::{CodeSide, DiffMode};
    use codeview_lsp::QueryKind;

    // Использование и определение сдвинуты в Working относительно коммита.
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let root = project.path();
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let definition = root.join("definition.go");
    let committed = "package compare\n\nvar value = 1\n";
    let working = "package compare\n\n// Дополнительная строка\nvar value = 2\n";
    let reference = root.join("use.go");
    let committed_use = "package compare\n\nfunc Read() int { return value }\n";
    let working_use = "package compare\n\nfunc Read() int { /* сдвиг */ return value }\n";
    fs::write(
        root.join("go.mod"),
        "module example.test/compare\n\ngo 1.20\n",
    )?;
    fs::write(&reference, committed_use)?;
    fs::write(&definition, committed)?;
    Repository::run_fixture_command(root, &["init", "-q", "-b", "main"]);
    Repository::run_fixture_command(root, &["add", "--all"]);
    Repository::run_fixture_command(root, &["commit", "-qm", "base"]);
    fs::write(&definition, working)?;
    fs::write(&reference, working_use)?;

    let mut ui = Ui::start(dirs, Some(root));
    ui.wait_for(|view, _| !view.changes.data.repositories.is_empty());
    let file = ui.frame(|view, _, _| {
        view.documents
            .keys()
            .find(|file| file.path().as_str() == "use.go")
            .unwrap()
            .clone()
    });
    request(&mut ui, HistoryAction::Project(file.root()));
    request(
        &mut ui,
        HistoryAction::Compare(Revision::Working, Revision::Branch("main".into())),
    );
    ui.cx.update(|cx| {
        ui.view.read(cx).canvas.clone().update(cx, |canvas, cx| {
            let mut options = canvas.diff_options().clone();
            options.mode = DiffMode::Split;
            canvas.set_diff_options(options, cx);
        });
    });
    ui.wait_for(|view, cx| view.canvas.read(cx).base_source_excerpt(&file).is_some());

    // Запрашиваем определения из обеих сторон того же сравнения.
    for (side, expected) in [(CodeSide::Base, working), (CodeSide::Current, committed)] {
        let target = ui.frame(|view, _, cx| {
            let canvas = view.canvas.read(cx);
            let source = if side == CodeSide::Base {
                canvas.base_source_excerpt(&file)
            } else {
                canvas.source_excerpt(&file)
            }
            .unwrap();
            let row = 2;
            let line = source.lines().get(row).unwrap();
            let offset = source.line_offset(row).unwrap();
            line_tokens(&file, line, (line.text(), offset))
                .into_iter()
                .filter_map(|token| token.target)
                .find(|token| token.name() == "value")
                .unwrap()
                .on_side(side)
                .unwrap()
        });
        ui.cx.update(|cx| {
            ui.view
                .update(cx, |view, cx| view.select_symbol((target, false), cx));
        });
        ui.wait_for(|view, _| !view.symbols.is_loading());

        // Совпадает диапазон выбранной ревизии, а не только имя файла.
        let expected = u32::try_from(expected.find("value").unwrap())?;
        ui.frame(|view, _, _| {
            assert!(view.symbol_error.is_none(), "{:?}", view.symbol_error);
            let answer = view
                .symbols
                .state()
                .overlay()
                .answers()
                .iter()
                .find(|answer| answer.kind() == QueryKind::Definition)
                .unwrap();
            assert!(view.current_answer(answer));
            let [entry] = answer.locations() else {
                panic!("Ожидалось одно определение")
            };
            let location = entry.location().workspace().unwrap();
            assert_eq!(location.file().path().as_str(), "definition.go");
            assert_eq!(location.range().start().get(), expected);
        });
        ui.cx.update(|cx| {
            ui.view
                .read(cx)
                .canvas
                .clone()
                .update(cx, codeview_canvas::CanvasView::clear_navigation_highlight);
        });
        ui.click(&format!("symbol-card:Definition:definition.go:{expected}"));
        ui.wait_for(|view, cx| {
            let canvas = view.canvas.read(cx);
            canvas.has_navigation_highlight()
                && canvas
                    .state()
                    .selection()
                    .selected_files()
                    .any(|file| file.path().as_str() == "definition.go")
        });
    }
    Ok(())
}

#[test]
fn diff_picker_tracks_live_edits_then_shows_parent_diff_until_escape() -> anyhow::Result<()> {
    // Arrange: HEAD, база ветки и рабочий файл содержат разные версии.
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let root = project.path();
    let file = root.join("lib.rs");
    Repository::run_fixture_command(root, &["init", "-q", "-b", "main"]);
    for version in ["base", "middle", "tip"] {
        fs::write(&file, format!("fn {version}() {{}}\n"))?;
        Repository::run_fixture_command(root, &["add", "--all"]);
        Repository::run_fixture_command(root, &["commit", "-qm", version]);
    }
    Repository::run_fixture_command(
        root,
        &["update-ref", "refs/remotes/origin/release", "HEAD~2"],
    );
    let middle = String::from_utf8(inspect(root, &["rev-parse", "HEAD^"]))?;
    let tip = inspect(root, &["rev-parse", "HEAD"]);
    fs::write(&file, "fn local() {}\n")?;
    let mut ui = Ui::start(dirs, Some(root));
    ui.wait_for(|view, _| view.documents.len() == 1);
    let id = ui.frame(|view, _, _| view.documents.keys().next().unwrap().clone());
    let wait_for_document = |ui: &mut Ui, expected: &str| {
        ui.wait_for(|view, _| {
            view.documents
                .get(&id)
                .is_some_and(|text| text.as_ref() == expected)
        });
    };
    let wait_for_base = |ui: &mut Ui, expected: &str| {
        ui.wait_for(|view, _| {
            view.changes
                .data
                .files
                .get(&id)
                .and_then(|change| change.base.as_deref())
                == Some(expected)
        });
    };
    ui.frame(|view, window, _| {
        assert!(window.try_find("git-compare-revisions").is_none());
        assert!(window.try_find("git-exit-comparison").is_none());
        assert_eq!(
            view.changes.data.files.get(&id).unwrap().base.as_deref(),
            Some("fn tip() {}\n")
        );
    });

    // Act: сравниваем с веткой, меняем файл и открываем прежний коммит.
    ui.click("canvas-git");
    ui.click("git-diff");
    ui.click("git-diff-mode-split");
    search(&mut ui, "git-pick-branch", "release")?;
    ui.frame(|_, window, _| {
        assert!(window.try_find("git-branch:refs/heads/main").is_none());
    });
    ui.click("git-branch:refs/remotes/origin/release");
    wait_for_base(&mut ui, "fn base() {}\n");
    fs::write(&file, "fn latest() {}\n")?;
    wait_for_document(&mut ui, "fn latest() {}\n");
    ui.frame(|view, window, cx| {
        assert!(window.try_find("git-compare-revisions").is_none());
        assert!(window.find("git-exit-comparison").visible());
        assert_eq!(
            view.changes.data.files.get(&id).unwrap().base.as_deref(),
            Some("fn base() {}\n")
        );
        assert_eq!(
            view.canvas.read(cx).diff_options().mode,
            codeview_canvas::DiffMode::Split
        );
    });
    ui.click("git-exit-comparison");
    wait_for_base(&mut ui, "fn tip() {}\n");
    search(&mut ui, "git-pick-commit", "MIDDLE")?;
    ui.frame(|_, window, _| {
        let tip = std::str::from_utf8(&tip).unwrap().trim();
        assert!(window.try_find(format!("git-commit:{tip}")).is_none());
    });
    ui.click(&format!("git-commit:{}", middle.trim()));

    // Assert: снимок сравнивается с родителем, а Esc возвращает последние правки.
    wait_for_document(&mut ui, "fn middle() {}\n");
    ui.frame(|view, window, _| {
        assert!(window.try_find("git-compare-revisions").is_none());
        assert!(window.find("git-exit-comparison").visible());
        assert_eq!(
            view.changes.data.files.get(&id).unwrap().base.as_deref(),
            Some("fn base() {}\n")
        );
    });
    ui.press(&["escape"]);
    ui.press(&["escape"]);
    wait_for_document(&mut ui, "fn latest() {}\n");
    assert_eq!(inspect(root, &["rev-parse", "HEAD"]), tip);
    assert_eq!(fs::read_to_string(&file)?, "fn latest() {}\n");
    Ok(())
}

#[test]
fn history_snapshot_swap_and_exit_do_not_checkout_or_lose_live_edits() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    let root = project.path();
    let file = root.join("lib.rs");
    Repository::run_fixture_command(root, &["init", "-q", "-b", "main"]);
    for version in ["old", "new"] {
        fs::write(&file, format!("fn {version}() {{}}\n"))?;
        Repository::run_fixture_command(root, &["add", "--all"]);
        Repository::run_fixture_command(root, &["commit", "-qm", version]);
    }
    let status = ["status", "--porcelain", "-z"];
    let head = ["rev-parse", "HEAD"];
    fs::write(&file, "fn local() {}\n")?;
    let before = inspect(root, &status);
    let tip = inspect(root, &head);
    let mut ui = Ui::start(dirs, Some(root));
    ui.wait_for(|view, _| view.documents.len() == 1);
    let id = ui.frame(|view, _, _| view.documents.keys().next().unwrap().clone());
    ui.cx.update(|cx| {
        ui.view.update(cx, crate::CodeView::show_history);
    });
    ui.wait_for(|view, _| !view.history.busy);
    let old = ui.frame(|view, _, _| {
        assert_eq!(view.history.commits.len(), 2);
        view.history.commits.last().unwrap().oid.clone()
    });
    ui.click(&format!("history-commit:{old}"));
    ui.click("history-snapshot");
    ui.wait_for(|view, _| !view.history.busy);
    ui.frame(|view, _, _| assert_eq!(view.documents.get(&id).unwrap().as_ref(), "fn old() {}\n"));
    let base = Revision::Commit(old);
    request(
        &mut ui,
        HistoryAction::Compare(base.clone(), Revision::Working),
    );
    ui.frame(|view, _, _| {
        let change = view.changes.data.files.get(&id).unwrap();
        assert_eq!(change.current.as_deref(), Some("fn local() {}\n"));
    });
    ui.click("canvas-git");
    ui.click("git-compare-revisions");
    ui.click("history-compare-swap");
    ui.click("history-compare-submit");
    ui.wait_for(|view, _| !view.history.busy);
    ui.frame(|view, _, _| {
        assert_eq!(view.history.comparison, Some((Revision::Working, base)));
        let change = view.changes.data.files.get(&id).unwrap();
        assert_eq!(change.base.as_deref(), Some("fn local() {}\n"));
        assert_eq!(change.current.as_deref(), Some("fn old() {}\n"));
    });
    assert_eq!(inspect(root, &status), before);
    assert_eq!(fs::read_to_string(&file)?, "fn local() {}\n");
    fs::write(&file, "fn latest() {}\n")?;
    ui.wait_for(|view, _| {
        view.coordinator
            .as_ref()
            .unwrap()
            .snapshot()
            .source()
            .get_file(&id)
            .is_some_and(|source| source.content() == b"fn latest() {}\n")
    });
    ui.frame(|view, _, _| assert_eq!(view.documents.get(&id).unwrap().as_ref(), "fn old() {}\n"));
    ui.click("canvas-git");
    ui.click("git-exit-comparison");
    ui.wait_for(|view, _| {
        view.documents
            .get(&id)
            .is_some_and(|text| text.as_ref() == "fn latest() {}\n")
    });
    assert_eq!(inspect(root, &status), before);
    assert_eq!(inspect(root, &head), tip);
    assert_eq!(inspect(root, &["branch", "--show-current"]), b"main\n");
    Ok(())
}
