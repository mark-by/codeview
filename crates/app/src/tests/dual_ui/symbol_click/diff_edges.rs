use codeview_canvas::{CodeSide, DiffMode, SourceExcerpt};
use codeview_model::FileId;

use super::*;
use crate::app::{
    git_lines::Repository,
    symbol_targets::{SymbolTarget, line_tokens},
};

#[test]
fn split_draws_links_on_both_revisions_after_a_byte_shift() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let storage = tempfile::tempdir()?;
    let root = project.path();
    let path = root.join("editor.rs");
    fs::write(&path, EDITOR)?;
    Repository::run_fixture_command(root, &["init", "-q", "-b", "main"]);
    Repository::run_fixture_command(root, &["add", "--all"]);
    Repository::run_fixture_command(root, &["commit", "-qm", "base"]);
    let working = EDITOR.replacen("fn one() {}", "fn one() {} // рабочая версия", 1);
    fs::write(&path, &working)?;

    let mut ui = open_project(&project, &storage);
    let file = ui.frame(|view, _, _| view.documents.keys().next().unwrap().clone());
    open_split(&mut ui, &file)?;
    let external = storage.path().join("external.rs");
    fs::write(&external, "fn external() {}\n")?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let lsp = Arc::new(runtime.block_on(LspWorkspace::with_client(
        file.root(),
        root.to_owned(),
        fake_client("nested-calls", &external),
    ))?);
    let (base, current) = ui.frame(|view, _, cx| {
        let canvas = view.canvas.read(cx);
        let base = canvas.base_source_excerpt(&file).unwrap();
        let current = canvas.source_excerpt(&file).unwrap();
        (
            edit_target((&file, CodeSide::Base), base),
            edit_target((&file, CodeSide::Current), current),
        )
    });

    ui.cx.update_window(ui.window, |_, _, cx| {
        ui.view.update(cx, |view, cx| {
            view.lsp = Some(lsp);
            view.select_symbol((base, false), cx);
        });
    })?;
    ui.wait_for(|view, _| !view.symbols.is_loading());

    ui.cx.update_window(ui.window, |_, _, cx| {
        ui.view
            .update(cx, |view, cx| view.select_symbol((current, true), cx));
    })?;
    ui.wait_for(|view, _| !view.symbols.is_loading());

    let base_site = u32::try_from(EDITOR.find("one();").unwrap())?;
    let current_site = u32::try_from(working.find("one();").unwrap())?;
    let destination = u32::try_from(EDITOR.find("one()").unwrap())?;
    ui.frame(|view, _, _| {
        assert!(view.symbol_error.is_none(), "{:?}", view.symbol_error);
        let links = view.symbol_anchors.link_offsets();
        assert!(links.contains(&(base_site, destination)));
        assert!(links.contains(&(current_site, destination)));
    });
    Ok(())
}

fn edit_target((file, side): (&FileId, CodeSide), source: &SourceExcerpt) -> SymbolTarget {
    let row = 2;
    let line = source.lines().get(row).unwrap();
    let start = source.line_offset(row).unwrap();
    line_tokens(file, line, (line.text(), start))
        .into_iter()
        .filter_map(|token| token.target)
        .find(|target| target.name() == "edit")
        .unwrap()
        .on_side(side)
        .unwrap()
}

fn open_split(ui: &mut Ui, file: &FileId) -> anyhow::Result<()> {
    ui.cx.update_window(ui.window, |_, _, cx| {
        ui.view.read(cx).canvas.clone().update(cx, |canvas, cx| {
            let mut options = canvas.diff_options().clone();
            options.mode = DiffMode::Split;
            canvas.set_diff_options(options, cx);
            canvas.set_diff_visible(true, cx);
        });
    })?;
    ui.wait_for(|view, cx| view.canvas.read(cx).base_source_excerpt(file).is_some());
    ui.cx.update(|cx| {
        ui.view
            .read(cx)
            .canvas
            .clone()
            .update(cx, codeview_canvas::CanvasView::fit_all);
    });
    Ok(())
}
