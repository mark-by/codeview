#![forbid(unsafe_code)]
//! Ленивые per-root LSP-сессии, JSON-RPC stdio и revision-tagged symbol queries.

pub(crate) mod capabilities;
pub(crate) mod client;
pub(crate) mod document;
mod environment;
pub(crate) mod error;
pub(crate) mod failure;
pub(crate) mod framing;
pub(crate) mod hierarchy;
pub(crate) mod mapper;
pub(crate) mod position;
pub(crate) mod profile;
pub(crate) mod query;
pub(crate) mod request;
pub(crate) mod root;
pub(crate) mod rpc;
pub(crate) mod rust_sandbox;
pub(crate) mod server_io;
pub(crate) mod session;
pub(crate) mod transport;
pub(crate) mod types;

pub use client::LspClient;
pub use document::{ChangeDocument, DocumentSnapshot, DocumentVersion, OpenDocument};
pub use environment::server_path;
pub use error::{LspError, PositionError, RequestError, TransportError};
pub use profile::{LaunchProfile, dotnet_host};
pub use request::{QueryTarget, SymbolQuery};
pub use session::ServerSession;
pub use types::{
    Capability, Language, NegotiatedCapabilities, PositionEncoding, QueryContext, QueryKind,
    QueryOutcome, QueryStatus, ServerState, TextSync,
};
