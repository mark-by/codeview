use std::{path::Path, sync::Arc};

use gpui_kit::{
    AppContext as _, Bounds, HeadlessAppContext, NoopTextSystem, PlatformInput, ScrollDelta,
    ScrollEvent, WeakEntity, WindowBounds, WindowOptions, assets::AllAssets, point, px, size,
    test::TestWindowExt as _,
};

use super::{Draft, IndexingEditor, project_label};
use crate::app::indexing::Rules;

#[test]
fn draft_changes_stay_local_until_rules_are_requested() {
    // Arrange: в сохранённых правилах уже есть одно исключение.
    let saved = Rules {
        respect_gitignore: true,
        watch: false,
        patterns: vec!["target".to_owned()],
    };
    let mut draft = Draft::from_rules(saved.clone());

    // Act: пользователь меняет только поля будущего Rules.
    draft.respect_gitignore = false;
    draft.watch = true;
    draft.add("dist".to_owned());

    // Assert: исходный snapshot не изменён, новый содержит весь черновик.
    assert!(!draft.respect_gitignore);
    assert!(draft.watch);
    assert!(saved.respect_gitignore);
    assert!(!saved.watch);
    assert_eq!(saved.patterns, ["target"]);
    let [target, dist] = draft.patterns.as_slice() else {
        panic!("черновик должен содержать два исключения");
    };
    assert_eq!(target.value, "target");
    assert_eq!(dist.value, "dist");
    let rules = draft.rules();
    assert!(!rules.respect_gitignore);
    assert!(rules.watch);
    assert_eq!(rules.patterns, ["target", "dist"]);
}

#[test]
fn project_label_disambiguates_equal_folder_names() {
    let alpha = Path::new("/work/alpha/demo");
    let beta = Path::new("/work/beta/demo");
    let other_alpha = Path::new("/archive/alpha/demo");
    assert_eq!(project_label(alpha, [alpha].into_iter()), "demo");
    assert_ne!(
        project_label(alpha, [alpha, beta].into_iter()),
        project_label(beta, [alpha, beta].into_iter())
    );
    assert_eq!(
        project_label(alpha, [alpha, beta, other_alpha].into_iter()),
        "demo · work/alpha"
    );
}

#[test]
fn long_exclusion_list_scrolls_to_apply() -> anyhow::Result<()> {
    let mut cx =
        HeadlessAppContext::with_asset_source(Arc::new(NoopTextSystem), Arc::new(AllAssets));
    let (window, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        let bounds = Bounds::new(gpui_kit::Point::default(), size(px(480.), px(320.)));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            show: false,
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                let mut editor = IndexingEditor::new(WeakEntity::new_invalid(), window, cx);
                for index in 0..40 {
                    editor.draft.add(format!("excluded-{index}"));
                }
                editor
            })
        })
    })?;
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("indexing-apply").bounds().bottom() > window.viewport_size().height);
        let event = ScrollEvent {
            position: point(px(24.), px(100.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-6000.))),
            ..Default::default()
        };
        window.dispatch_event(PlatformInput::Scroll(event), cx);
    })?;
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let apply = window.find("indexing-apply");
        assert!(apply.visible());
        assert!(apply.bounds().bottom() <= window.viewport_size().height);
    })?;
    Ok(())
}

#[test]
fn duplicate_exclusions_keep_distinct_stable_ids() {
    // Arrange: persistence допускает повторяющиеся значения масок.
    let rules = Rules {
        respect_gitignore: true,
        watch: true,
        patterns: vec!["target".to_owned(), "target".to_owned()],
    };
    let mut draft = Draft::from_rules(rules);
    let [first, _] = draft.patterns.as_slice() else {
        panic!("правила должны содержать два исключения");
    };
    let first_id = first.id;

    // Act: пользователь добавляет ещё одну такую же маску.
    draft.add("target".to_owned());

    // Assert: Remove каждой строки адресует отдельный retained control.
    let [first, second, third] = draft.patterns.as_slice() else {
        panic!("черновик должен содержать три исключения");
    };
    assert_ne!(first.id, second.id);
    assert_ne!(second.id, third.id);
    assert_eq!(first.id, first_id);
}
