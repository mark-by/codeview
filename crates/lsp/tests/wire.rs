//! Проверки публичного LSP-клиента через реальный JSON-RPC stdio fake server.

#[path = "wire"]
mod wire {
    mod lifecycle;
    mod queries;
    mod readiness;
    mod support;
}
