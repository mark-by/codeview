use std::path::Path;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::PersistenceError;

/// Вид версионируемого хранилища.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum StorageKind {
    /// Durable workspace в Application Support.
    Workspace,
    /// Disposable derived data в Caches.
    DerivedCache,
}

pub(crate) struct StorageSchema {
    kind: StorageKind,
    version: u32,
    definition: &'static str,
}

pub(crate) const WORKSPACE_SCHEMA: StorageSchema = StorageSchema {
    kind: StorageKind::Workspace,
    version: 1,
    definition: "
CREATE TABLE workspace (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    settings TEXT NOT NULL
);
",
};

pub(crate) const DERIVED_SCHEMA: StorageSchema = StorageSchema {
    kind: StorageKind::DerivedCache,
    version: 1,
    definition: "
CREATE TABLE metadata (
    name TEXT PRIMARY KEY,
    value INTEGER NOT NULL
);
INSERT INTO metadata (name, value) VALUES ('fencing_token', 0);
CREATE TABLE generations (
    cache_key TEXT PRIMARY KEY,
    generation INTEGER NOT NULL,
    payload BLOB NOT NULL
);
",
};

pub(crate) fn open_with_schema(
    path: &Path,
    schema: &StorageSchema,
) -> Result<Connection, PersistenceError> {
    let connection = Connection::open(path)?;
    let found: u32 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    match found {
        0 => initialize_atomically(&connection, schema)?,
        version if version == schema.version => {}
        version => {
            return Err(PersistenceError::UnsupportedSchema {
                kind: schema.kind,
                found: version,
                expected: schema.version,
            });
        }
    }
    Ok(connection)
}

fn initialize_atomically(
    connection: &Connection,
    schema: &StorageSchema,
) -> Result<(), PersistenceError> {
    connection.execute_batch("BEGIN IMMEDIATE")?;
    if let Err(error) = initialize(connection, schema) {
        if let Err(rollback_error) = connection.execute_batch("ROLLBACK") {
            tracing::warn!(%rollback_error, "не удалось откатить инициализацию хранилища");
        }
        return Err(error);
    }
    connection.execute_batch("COMMIT")?;
    Ok(())
}

fn initialize(connection: &Connection, schema: &StorageSchema) -> Result<(), PersistenceError> {
    connection.execute_batch(schema.definition)?;
    connection.pragma_update(None, "user_version", schema.version)?;
    Ok(())
}

pub(crate) const fn is_malformed(error: &PersistenceError) -> bool {
    matches!(
        error,
        PersistenceError::Sqlite(rusqlite::Error::SqliteFailure(code, _))
            if matches!(
                code.code,
                rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase
            )
    )
}
