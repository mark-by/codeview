//! Прикладная композиция GPUI и локального workspace CodeView.

#![forbid(unsafe_code)]

mod changes;
mod commands;
mod context_menu;
mod file_outline;
mod file_tree;
mod git_lines;
mod history;
mod indexing;
mod lenses;
mod lsp_workspace;
mod managed_server;
mod mcp;
mod navigation;
mod notes;
mod palette;
mod render;
mod roots;
mod runtime;
mod saved_views;
mod searching;
mod server_control;
mod settings;
mod shell;
mod shortcuts;
mod snapshot;
mod status;
mod symbol_layer;
mod symbol_overlay;
mod symbol_panel;
mod symbol_selection;
mod symbol_targets;
mod symbols;
mod theme;
mod title_bar;
mod updates;
mod view_state;
mod welcome;
mod workspace;
mod workspace_trace;

pub use shell::{CodeView, bind_keys};
pub use theme::install as install_theme;

#[cfg(test)]
mod tests;
