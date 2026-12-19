use std::{fs, sync::Arc};

use codeview_lsp::{Language, ServerState};
use codeview_persistence::AppDirectories;
use gpui_kit::test::TestWindowExt as _;

use super::Ui;
use crate::app::{
    lsp_workspace::LspWorkspace, server_control::ServerAction, tests::lsp_workflow::fake_client,
};

#[cfg(unix)]
#[test]
fn local_start_overlapping_global_verify_launches_the_new_executable() -> anyhow::Result<()> {
    overlap_global_verify(ServerAction::Start)
}

#[cfg(unix)]
#[test]
fn local_stop_overlapping_global_verify_leaves_the_new_executable_ready() -> anyhow::Result<()> {
    overlap_global_verify(ServerAction::Stop)
}

#[cfg(unix)]
fn overlap_global_verify(action: ServerAction) -> anyhow::Result<()> {
    use std::{os::unix::fs::PermissionsExt as _, path::Path};

    use codeview_lsp::{LaunchProfile, LspClient};

    let storage = tempfile::tempdir()?;
    let home = storage.path();
    let dirs = AppDirectories::from_roots(&home.join("support"), &home.join("cache"));
    let project = home.join("project");
    fs::create_dir(&project)?;
    fs::write(project.join("main.py"), "x = 1")?;
    let probe_started = home.join("probe-started");
    let release_probe = home.join("release-probe");
    let launched = home.join("launched-new");
    let fake_server = Path::new(env!("CARGO_MANIFEST_DIR")).join("../lsp/tests/fake_server.py");
    let old = home.join("old-server");
    let new = home.join("new-server");
    let exec = format!(
        "exec python3 '{}' --mode full --external-uri file:///other.py",
        fake_server.display()
    );
    fs::write(&old, format!("#!/bin/sh\n{exec}\n"))?;
    fs::write(
        &new,
        format!(
            "#!/bin/sh\nif [ \"${{PWD##*/}}\" = workspace ]; then\n\
             : > '{}'\nwhile [ ! -f '{}' ]; do sleep 0.01; done\n\
             else\n: > '{}'\nfi\n{exec}\n",
            probe_started.display(),
            release_probe.display(),
            launched.display(),
        ),
    )?;
    fs::set_permissions(&old, fs::Permissions::from_mode(0o700))?;
    fs::set_permissions(&new, fs::Permissions::from_mode(0o700))?;
    let language = Language::Python;
    let client = LspClient::new().with_profile(LaunchProfile::local(language, old)?);
    let mut ui = Ui::start(dirs, Some(&project));
    ui.wait_for(|view, _| view.documents.len() == 1);
    let root = ui.frame(|view, _, _| view.settings.as_ref().unwrap().root().id());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let lsp = runtime.block_on(LspWorkspace::with_client(root, project, client))?;
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, _| view.lsp = Some(Arc::new(lsp)));
    });
    let run = |ui: &mut Ui, root, action| {
        ui.cx.update(|cx| {
            ui.view.update(cx, |view, cx| {
                view.server_action(((root, language), action), cx);
            });
        });
    };
    let stop = matches!(action, ServerAction::Stop);
    if stop {
        run(&mut ui, Some(root), ServerAction::Start);
        ui.wait_for(|view, _| view.server_info(root, language).state == ServerState::Running);
    }

    // Удерживаем Verify на initialize, пока другая сессия отправляет Start или Stop.
    run(&mut ui, None, ServerAction::Verify(new.clone()));
    ui.wait_for(|_, _| probe_started.exists());
    run(&mut ui, Some(root), action);
    fs::write(release_probe, "")?;
    ui.wait_for(|view, _| {
        !view.server_info(None, language).operation.busy
            && !view.server_info(root, language).operation.busy
    });

    // Проверяем состояние Stop или исполняемый файл реально поднятого процесса Start.
    ui.frame(|view, _, _| {
        let info = view.server_info(root, language);
        assert_eq!(info.executable.as_ref(), Some(&new));
        if stop {
            assert_eq!(info.state, ServerState::Ready { executable: new });
        } else {
            assert_eq!(info.state, ServerState::Running);
            assert!(launched.exists());
        }
    });
    Ok(())
}

#[test]
fn retry_keeps_the_selected_project_and_server_after_installation_failure() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    fs::write(project.path().join("main.py"), "x = 1")?;
    // Файл вместо каталога блокирует установку до первого сетевого запроса.
    fs::create_dir_all(dirs.application_support_dir())?;
    fs::write(dirs.application_support_dir().join("servers"), "occupied")?;
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, _| view.documents.len() == 1);
    let root = ui.frame(|view, _, _| view.settings.as_ref().unwrap().root().id());
    let initial = ui.frame(|view, _, _| view.server_info(root, Language::Python));
    ui.click("open-settings");
    ui.click("settings-nav-language-servers");
    ui.click("language-server-open:python");
    if ui.frame(|_, window, _| window.try_find("language-server-change").is_some()) {
        ui.click("language-server-change");
    }
    ui.click("language-server-choice-basedpyright");
    for (generation, button) in [(1, "language-server-install"), (2, "language-server-retry")] {
        ui.click(button);
        ui.wait_for(|view, _| {
            let info = view.server_info(root, Language::Python);
            !info.operation.busy && info.operation.generation == generation
        });
        ui.frame(|view, window, _| {
            let info = view.server_info(root, Language::Python);
            assert_eq!(info.executable, initial.executable);
            assert_eq!(info.state, initial.state);
            assert!(window.find("language-server-install-error").visible());
        });
    }
    ui.click("language-server-choose-another");
    ui.frame(|_, window, _| {
        assert!(window.find("language-server-choice-local").visible());
    });
    Ok(())
}

#[cfg(unix)]
#[test]
fn server_editor_preserves_input_and_running_session_on_cancel() -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    let storage = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    fs::write(project.path().join("main.py"), "x = 1")?;
    let executable = storage.path().join("language server");
    let server = include_str!("../../../../lsp/tests/fake_server.py");
    let script = format!(
        "#!/usr/bin/env python3\nimport sys\nsys.argv[1:] = ['--mode', 'full', '--external-uri', 'file:///other.py']\n{server}"
    );
    fs::write(&executable, script)?;
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700))?;
    let mut ui = Ui::start(dirs, Some(project.path()));
    ui.wait_for(|view, _| view.documents.len() == 1);
    let root = ui.frame(|view, _, _| view.settings.as_ref().unwrap().root().id());
    ui.click("open-settings");
    ui.click("settings-nav-language-servers");
    ui.click("language-server-open:python");
    if ui.frame(|_, window, _| window.try_find("language-server-change").is_some()) {
        ui.click("language-server-change");
    }
    ui.click("language-server-choice-local");
    let verify = |ui: &mut Ui, path: &str| {
        ui.cx
            .update_window(ui.window, |_, window, cx| {
                window.click("language-server-executable", cx);
                window.press("secondary-a", cx);
                window.input(path, cx);
            })
            .unwrap();
        ui.cx.run_until_parked();
        ui.click("language-server-verify");
        ui.wait_for(|view, _| !view.server_info(root, Language::Python).operation.busy);
    };
    verify(&mut ui, "codeview-missing-test-server");
    ui.frame(|_, window, _| {
        assert!(window.find("language-server-verify-error").visible());
        assert_eq!(
            window.find("language-server-executable").value(),
            Some("codeview-missing-test-server")
        );
    });
    verify(&mut ui, executable.to_str().unwrap());
    ui.frame(|_, window, _| {
        assert_eq!(
            window.find("language-server-detail-status").label(),
            Some("Ready to start")
        );
        assert!(window.try_find("language-server-executable-path").is_none());
    });
    ui.click("language-server-start");
    ui.wait_for(|view, _| view.server_info(root, Language::Python).state == ServerState::Running);
    ui.click("language-server-change");
    ui.click("language-server-choice-pyright");
    ui.click("language-server-choose-cancel");
    ui.frame(|view, window, _| {
        let info = view.server_info(root, Language::Python);
        assert_eq!(info.executable.as_ref(), Some(&executable));
        assert_eq!(
            window.find("language-server-detail-status").label(),
            Some("Running")
        );
    });
    ui.click("language-server-stop");
    ui.wait_for(|view, _| {
        matches!(
            view.server_info(root, Language::Python).state,
            ServerState::Ready { .. }
        )
    });
    assert_eq!(fs::read_dir(project.path())?.count(), 1);
    Ok(())
}

#[test]
fn failed_server_change_keeps_running_process_and_stop_preserves_policy() -> anyhow::Result<()> {
    let storage = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let dirs = AppDirectories::from_roots(
        &storage.path().join("support"),
        &storage.path().join("cache"),
    );
    fs::write(project.path().join("lib.rs"), "fn run() {}")?;
    let mut ui = Ui::start(dirs.clone(), Some(project.path()));
    ui.wait_for(|view, _| view.documents.len() == 1);
    let root = ui.frame(|view, _, _| view.settings.as_ref().unwrap().root().id());
    let client = fake_client("nested-calls", &storage.path().join("external.rs"));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let lsp = runtime.block_on(LspWorkspace::with_client(
        root,
        project.path().to_owned(),
        client,
    ))?;
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, _| view.lsp = Some(Arc::new(lsp)));
    });
    let run = |ui: &mut Ui, action| {
        ui.cx.update(|cx| {
            ui.view.update(cx, |view, cx| {
                view.server_action(((root, Language::Rust), action), cx);
            });
        });
        ui.wait_for(|view, _| !view.server_info(root, Language::Rust).operation.busy);
        ui.frame(|view, _, _| view.server_info(root, Language::Rust))
    };
    assert!(!run(&mut ui, ServerAction::AutoStart(false)).auto_start);
    assert_eq!(
        run(&mut ui, ServerAction::Start).state,
        ServerState::Running
    );
    let missing = storage.path().join("missing");
    let failed = run(&mut ui, ServerAction::Verify(missing));
    assert!(failed.error.is_some());
    assert_eq!(failed.state, ServerState::Running);
    assert_eq!(
        run(&mut ui, ServerAction::Restart).state,
        ServerState::Running
    );
    let stopped = run(&mut ui, ServerAction::Stop);
    assert!(matches!(stopped.state, ServerState::Ready { .. }));
    assert!(!stopped.auto_start);
    let target = ui.frame(|view, _, cx| {
        let (file, document) = view.documents.iter().next().unwrap();
        let source = view.canvas.read(cx).source_excerpt(file).unwrap();
        let block = source
            .declaration(codeview_model::ByteOffset::new(3))
            .unwrap();
        crate::app::symbol_targets::SymbolTarget::declaration((file, document), source, block)
            .unwrap()
    });
    ui.cx.update(|cx| {
        ui.view.update(cx, |view, cx| {
            view.select_symbol((target.clone(), false), cx);
            assert!(
                view.symbol_error
                    .as_ref()
                    .is_some_and(|text| text.contains("Start"))
            );
            assert_eq!(view.server_info(root, Language::Rust).state, stopped.state);
        });
    });
    drop(ui);
    let mut restored = Ui::start(dirs, None);
    restored.wait_for(|view, _| view.documents.len() == 1);
    restored.frame(|view, _, _| {
        assert!(!view.server_info(root, Language::Rust).auto_start);
    });
    Ok(())
}
