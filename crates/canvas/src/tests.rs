use crate::{Camera, CanvasDelta, CanvasPoint, CanvasRect, CanvasState, Selection, Viewport};

mod file_fit;
mod folder_frames;
mod gestures;
mod layout;
mod render;
mod symbol_blocks;
use codeview_model::{FileId, RelativePath, RootId, SymbolId};

use super::test_support::open_headless_window as open_canvas_window;

fn test_root() -> RootId {
    static ROOT: std::sync::LazyLock<RootId> = std::sync::LazyLock::new(RootId::new);
    *ROOT
}

#[test]
fn reset_connections_preserves_limit_and_graph_preferences() {
    let mut display = crate::DisplayFilters::default();
    display.set_ordinary_edge_limit(32);
    display.set_show_file_names(false);
    display.set_highlight_selected_connections(false);
    display.set_incoming(false);
    display.set_outgoing(false);
    display.set_depth(2);
    display.set_only_selected_paths(true);
    assert!(!display.incoming() && !display.outgoing());
    assert_eq!(display.depth(), 2);
    assert!(display.only_selected_paths());

    display.reset_connections();

    assert!(display.incoming() && display.outgoing());
    assert_eq!(display.depth(), 1);
    assert!(!display.only_selected_paths());
    assert_eq!(display.ordinary_edge_limit(), 32);
    assert!(!display.show_file_names());
    assert!(!display.highlight_selected_connections());
}

fn file(path: &str) -> FileId {
    let root = RootId::new();
    let path = RelativePath::new(path).expect("тестовый путь должен быть валидным");
    FileId::new(root, path)
}

#[test]
fn camera_pans_and_zooms_without_changing_the_other_coordinate() {
    let mut camera = Camera::default();

    camera.pan_by(CanvasDelta::new(12.0, -7.0));
    assert!(camera.zoom_by(1.25));

    let offset = camera.offset();
    assert!((offset.x() - 12.0).abs() < f32::EPSILON);
    assert!((offset.y() + 7.0).abs() < f32::EPSILON);
    assert!((camera.zoom() - 1.25).abs() < f32::EPSILON);
}

#[test]
fn camera_rejects_invalid_zoom_and_preserves_the_previous_value() {
    let mut camera = Camera::default();
    let previous = camera.zoom().to_bits();

    assert!(!camera.zoom_by(0.0));
    assert!(!camera.zoom_by(f32::NAN));
    assert_eq!(camera.zoom().to_bits(), previous);
}

#[test]
fn camera_fit_restores_the_origin_and_unit_zoom() {
    let mut camera = Camera::default();
    camera.pan_by(CanvasDelta::new(40.0, 20.0));
    assert!(camera.zoom_by(2.0));

    camera.fit();

    assert_eq!(camera.offset().x().to_bits(), 0.0f32.to_bits());
    assert_eq!(camera.offset().y().to_bits(), 0.0f32.to_bits());
    assert_eq!(camera.zoom().to_bits(), 1.0f32.to_bits());
}

#[test]
fn camera_fit_contains_wide_content_with_a_nonzero_origin() {
    let mut camera = Camera::default();
    let content = CanvasRect::new(CanvasPoint::new(-20_000.0, 100.0), 100_000.0, 10_000.0);

    assert!(camera.fit_to(content, Viewport::new(564.0, 400.0)));

    let fitted = content.to_screen(&camera);
    assert!((fitted.origin().x() - 32.0).abs() < 0.001, "{fitted:?}");
    assert!((fitted.right() - 532.0).abs() < 0.001, "{fitted:?}");
    assert!((fitted.center().y() - 200.0).abs() < 0.001, "{fitted:?}");
}

#[test]
fn replace_and_toggle_update_file_membership_by_domain_id() {
    let first = file("src/first.rs");
    let second = file("src/second.rs");
    let mut selection = Selection::default();

    selection.replace_file(first.clone());
    selection.toggle_file(second.clone());
    selection.toggle_file(first);

    let selected: Vec<_> = selection.selected_files().collect();
    assert_eq!(selected, [&second]);
}

#[test]
fn range_selection_uses_visible_order_and_drops_outside_files() {
    let ordered = [file("a.rs"), file("b.rs"), file("c.rs"), file("d.rs")];
    let outside = file("outside.rs");
    let mut selection = Selection::default();
    selection.replace_file(outside);
    selection.replace_file(ordered[1].clone());

    selection.select_file_range(ordered[2].clone(), &ordered);

    let selected: Vec<_> = selection.selected_files().cloned().collect();
    assert_eq!(selected, [ordered[1].clone(), ordered[2].clone()]);
}

#[test]
fn clearing_selection_clears_files_symbols_and_range_anchor() {
    let selected_file = file("src/lib.rs");
    let symbol = SymbolId::new(selected_file.clone(), vec!["run".into()])
        .expect("тестовый символ должен иметь путь");
    let mut state = CanvasState::default();
    state.selection_mut().replace_file(selected_file.clone());
    state.selection_mut().replace_symbol(symbol);

    state.selection_mut().clear();
    assert!(!state.selection().has_selection());

    let visible = [selected_file.clone()];
    state
        .selection_mut()
        .select_file_range(selected_file.clone(), &visible);

    let selected: Vec<_> = state.selection().selected_files().collect();
    assert_eq!(selected, [&selected_file]);
}
