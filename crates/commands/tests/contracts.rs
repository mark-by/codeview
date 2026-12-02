//! Behavior-тесты публичного контракта общего command registry.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use codeview_model::{RootId, RootRevision};

use codeview_commands::{
    Capability, CommandDescriptor, CommandId, CommandOrigin, CommandRegistry, DispatchContext,
    DispatchError, EnabledPolicy, HumanOrigin, RegistrationError, WorkspaceContext,
};

#[expect(
    clippy::expect_used,
    reason = "тестовые идентификаторы команд являются проверенными константами"
)]
fn command_id(value: &str) -> CommandId {
    CommandId::new(value).expect("test command id must be valid")
}

fn descriptor(id: &str, capability: Capability) -> CommandDescriptor {
    CommandDescriptor::new(command_id(id), "Test command", capability)
}

const fn human_context(root: RootId) -> DispatchContext {
    DispatchContext::new(CommandOrigin::Human(HumanOrigin::Palette))
        .with_workspace(WorkspaceContext::new(root, RootRevision::new(7)))
}

#[test]
fn human_command_is_not_implicitly_allowed_for_mcp() {
    let calls = Arc::new(AtomicUsize::new(0));
    let owner_calls = Arc::clone(&calls);
    let mut registry = CommandRegistry::default();
    registry
        .allowlist_mut()
        .allow_human(command_id("workspace.rescan"));
    registry
        .register(
            descriptor("workspace.rescan", Capability::MutateWorkspace),
            move |_| {
                owner_calls.fetch_add(1, Ordering::Relaxed);
                Ok(())
            },
        )
        .unwrap();

    let result = registry.dispatch(
        &command_id("workspace.rescan"),
        &DispatchContext::new(CommandOrigin::Mcp),
    );

    assert!(matches!(result, Err(DispatchError::OriginDenied { .. })));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn allowlisted_mcp_read_command_reaches_owner() {
    let calls = Arc::new(AtomicUsize::new(0));
    let owner_calls = Arc::clone(&calls);
    let mut registry = CommandRegistry::default();
    registry.allowlist_mut().allow_mcp(command_id("graph.read"));
    registry
        .register(
            descriptor("graph.read", Capability::ReadWorkspace),
            move |_| {
                owner_calls.fetch_add(1, Ordering::Relaxed);
                Ok(())
            },
        )
        .unwrap();

    registry
        .dispatch(
            &command_id("graph.read"),
            &DispatchContext::new(CommandOrigin::Mcp),
        )
        .unwrap();

    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

#[test]
fn mcp_cannot_dispatch_filesystem_mutation_even_when_allowlisted() {
    let mut registry = CommandRegistry::default();
    registry
        .allowlist_mut()
        .allow_mcp(command_id("file.rename"));
    registry
        .register(
            descriptor("file.rename", Capability::MutateFilesystem),
            |_| Ok(()),
        )
        .unwrap();

    let result = registry.dispatch(
        &command_id("file.rename"),
        &DispatchContext::new(CommandOrigin::Mcp),
    );

    assert!(matches!(
        result,
        Err(DispatchError::CapabilityDenied { .. })
    ));
}

#[test]
fn disabled_command_does_not_reach_owner() {
    let calls = Arc::new(AtomicUsize::new(0));
    let owner_calls = Arc::clone(&calls);
    let disabled = descriptor("canvas.fit", Capability::MutateView)
        .with_enabled_policy(EnabledPolicy::dynamic(|_| false));
    let mut registry = CommandRegistry::default();
    registry
        .allowlist_mut()
        .allow_human(command_id("canvas.fit"));
    registry
        .register(disabled, move |_| {
            owner_calls.fetch_add(1, Ordering::Relaxed);
            Ok(())
        })
        .unwrap();

    let result = registry.dispatch(&command_id("canvas.fit"), &human_context(RootId::new()));

    assert!(matches!(result, Err(DispatchError::Disabled { .. })));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn lookup_uses_stable_command_id_after_other_registrations() {
    let mut registry = CommandRegistry::default();
    registry
        .register(
            descriptor("canvas.fit", Capability::MutateView).with_shortcut("Shift+F"),
            |_| Ok(()),
        )
        .unwrap();
    registry
        .register(descriptor("search.open", Capability::ReadWorkspace), |_| {
            Ok(())
        })
        .unwrap();

    let found = registry.descriptor(&command_id("canvas.fit")).unwrap();

    assert_eq!(found.id(), &command_id("canvas.fit"));
    assert_eq!(found.id().as_str(), "canvas.fit");
    assert_eq!(String::from(command_id("canvas.fit")), "canvas.fit");
    assert_eq!(found.title(), "Test command");
    assert_eq!(found.shortcut(), Some("Shift+F"));
}

#[test]
fn duplicate_stable_id_is_rejected() {
    let mut registry = CommandRegistry::default();
    registry
        .register(descriptor("canvas.fit", Capability::MutateView), |_| Ok(()))
        .unwrap();

    let result = registry.register(descriptor("canvas.fit", Capability::MutateView), |_| Ok(()));

    assert!(matches!(
        result,
        Err(RegistrationError::DuplicateCommand(_))
    ));
}

#[test]
fn allowed_human_command_routes_context_to_registered_owner() {
    let calls = Arc::new(AtomicUsize::new(0));
    let owner_calls = Arc::clone(&calls);
    let expected_root = RootId::new();
    let mut registry = CommandRegistry::default();
    registry
        .allowlist_mut()
        .allow_human(command_id("canvas.fit"));
    registry
        .register(
            descriptor("canvas.fit", Capability::MutateView),
            move |context| {
                assert_eq!(context.origin(), CommandOrigin::Human(HumanOrigin::Palette));
                assert_eq!(context.workspace().unwrap().root(), expected_root);
                assert_eq!(
                    context.workspace().unwrap().revision(),
                    RootRevision::new(7)
                );
                owner_calls.fetch_add(1, Ordering::Relaxed);
                Ok(())
            },
        )
        .unwrap();

    registry
        .dispatch(&command_id("canvas.fit"), &human_context(expected_root))
        .unwrap();

    assert_eq!(calls.load(Ordering::Relaxed), 1);
}
