#![forbid(unsafe_code)]
//! Ленивые per-root LSP-сессии, JSON-RPC stdio и revision-tagged symbol queries.

pub use protocol::*;

#[path = "."]
mod protocol {
    mod capabilities;
    mod client;
    mod document;
    mod environment;
    mod error;
    mod failure;
    mod framing;
    mod hierarchy;
    mod mapper;
    mod position;
    mod profile;
    mod query;
    mod request;
    mod root;
    mod rpc;
    mod rust_sandbox;
    mod server_io;
    mod session;
    mod transport;
    mod types;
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
}
