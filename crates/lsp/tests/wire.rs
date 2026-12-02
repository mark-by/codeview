//! Проверки публичного LSP-клиента через реальный JSON-RPC stdio fake server.

#[path = "wire/lifecycle.rs"]
mod lifecycle;
#[path = "wire/queries.rs"]
mod queries;
#[path = "wire/readiness.rs"]
mod readiness;
#[path = "wire/support/mod.rs"]
mod support;
