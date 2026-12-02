#![forbid(unsafe_code)]
//! Детерминированные раскладки без зависимости от интерфейса.

mod code;
mod geometry;
mod groups;
mod snapshot;
mod tree_map;

pub use code::{CodeLayout, CodeMeasurements};
pub use geometry::{Extent, Rect};
pub use snapshot::{DirtyLayout, LayoutError, LayoutSnapshot};
pub use tree_map::TreeMap;

#[cfg(test)]
mod tests;
