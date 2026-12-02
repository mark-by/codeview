#![forbid(unsafe_code)]
//! Статические зависимости и их проекция на видимые узлы.

mod filter;
mod identity;
mod projection;
mod store;

pub use filter::{DisplayFilter, ProjectionOptions};
pub use identity::{ByteSize, EdgeId, FolderId, NodeId};
pub use projection::{ProjectedEdge, Projection};
pub use store::{FileGraph, GraphDelta, GraphError, StaticGraph};

#[cfg(test)]
mod tests;
