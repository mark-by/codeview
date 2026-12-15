use std::{fs, path::Path, process::Command};

use codeview_persistence::AppDirectories;

use super::Ui;
use crate::{git_lines::history::Revision, history::HistoryAction, tests::git_lines::git};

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
    git(root, &["init", "-q", "-b", "main"]);
    for version in ["old", "new"] {
        fs::write(&file, format!("fn {version}() {{}}\n"))?;
        git(root, &["add", "--all"]);
        git(root, &["commit", "-qm", version]);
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
        ui.view.update(cx, |view, cx| view.show_history(cx));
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
            .is_some_and(|source| source.content().as_ref() == b"fn latest() {}\n")
    });
    ui.frame(|view, _, _| assert_eq!(view.documents.get(&id).unwrap().as_ref(), "fn old() {}\n"));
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
