use std::path::Path;

use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Serialize, de::DeserializeOwned};
use uuid::Uuid;

use super::database::{DERIVED_SCHEMA, is_malformed, open_with_schema};
use crate::{
    AppDirectories, CacheKey, CachedGeneration, Generation, PersistenceError, StorageKind,
};

/// Disposable derived cache с атомарными generations и fencing tokens.
#[derive(Debug)]
pub struct DerivedCache {
    connection: Mutex<Connection>,
}

impl DerivedCache {
    /// Открывает derived cache, пересоздавая повреждённую или несовместимую базу.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку, если повреждённую базу нельзя отложить или новую нельзя создать.
    pub fn open(directories: &AppDirectories) -> Result<Self, PersistenceError> {
        directories.create_cache()?;
        let path = directories.derived_database_path();
        let connection = match open_derived(&path) {
            Ok(connection) => connection,
            Err(error) if is_malformed(&error) || is_old_derived_schema(&error) => {
                quarantine(&path)?;
                open_derived(&path)?
            }
            Err(error) => return Err(error),
        };
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    /// Выдаёт fencing token и отзывает право записи у предыдущего writer.
    ///
    /// # Errors
    ///
    /// Возвращает SQLite-ошибку или исчерпание диапазона token.
    pub fn begin_writer(&self) -> Result<CacheWriter<'_>, PersistenceError> {
        let token = {
            let mut connection = self.connection.lock();
            let transaction =
                connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let current = fencing_token(&transaction)?;
            let token = current
                .checked_add(1)
                .ok_or(PersistenceError::CounterExhausted("fencing token"))?;
            transaction.execute(
                "UPDATE metadata SET value = ?1 WHERE name = 'fencing_token'",
                params![to_sql_counter(token, "fencing token")?],
            )?;
            transaction.commit()?;
            drop(connection);
            token
        };
        Ok(CacheWriter { cache: self, token })
    }

    /// Загружает последнее поколение; malformed payload удаляется как cache miss.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку доступа SQLite; ошибка десериализации derived-значения восстанавливается.
    pub fn load_generation<T: DeserializeOwned>(
        &self,
        key: &CacheKey,
    ) -> Result<Option<CachedGeneration<T>>, PersistenceError> {
        let encoded_key = encode_key(key)?;
        let row = self
            .connection
            .lock()
            .query_row(
                "SELECT generation, payload FROM generations WHERE cache_key = ?1",
                params![encoded_key],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?)),
            )
            .optional()?;
        let Some((raw_generation, payload)) = row else {
            return Ok(None);
        };
        let generation = Generation::new(from_sql_counter(raw_generation, "generation")?);
        match serde_json::from_slice(&payload) {
            Ok(value) => Ok(Some(CachedGeneration::new(generation, value))),
            Err(error) => {
                tracing::warn!(%error, "отброшено повреждённое derived-поколение");
                self.connection.lock().execute(
                    "DELETE FROM generations WHERE cache_key = ?1",
                    params![encoded_key],
                )?;
                Ok(None)
            }
        }
    }
}

/// Writer, чей fencing token проверяется в каждой атомарной транзакции.
#[derive(Debug)]
pub struct CacheWriter<'cache> {
    cache: &'cache DerivedCache,
    token: u64,
}

impl CacheWriter<'_> {
    /// Атомарно записывает следующее поколение для ключа.
    ///
    /// # Errors
    ///
    /// Возвращает [`PersistenceError::StaleWriter`], ошибку кодирования или SQLite.
    pub fn write_generation<T: Serialize>(
        &self,
        key: &CacheKey,
        value: &T,
    ) -> Result<Generation, PersistenceError> {
        let encoded_key = encode_key(key)?;
        let payload = serde_json::to_vec(value).map_err(|source| PersistenceError::Encode {
            kind: StorageKind::DerivedCache,
            source,
        })?;
        let generation = {
            let mut connection = self.cache.connection.lock();
            let transaction =
                connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            ensure_current_writer(&transaction, self.token)?;
            let generation = next_generation(&transaction, &encoded_key)?;
            transaction.execute(
                "INSERT INTO generations (cache_key, generation, payload) VALUES (?1, ?2, ?3)
                 ON CONFLICT(cache_key) DO UPDATE SET generation = excluded.generation,
                 payload = excluded.payload",
                params![
                    encoded_key,
                    to_sql_counter(generation.get(), "generation")?,
                    payload
                ],
            )?;
            transaction.commit()?;
            drop(connection);
            generation
        };
        Ok(generation)
    }
}

fn ensure_current_writer(
    transaction: &Transaction<'_>,
    token: u64,
) -> Result<(), PersistenceError> {
    let current = fencing_token(transaction)?;
    if current != token {
        return Err(PersistenceError::StaleWriter {
            expected: current,
            actual: token,
        });
    }
    Ok(())
}

fn next_generation(
    transaction: &Transaction<'_>,
    encoded_key: &str,
) -> Result<Generation, PersistenceError> {
    let current = transaction
        .query_row(
            "SELECT generation FROM generations WHERE cache_key = ?1",
            params![encoded_key],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .map(|raw| from_sql_counter(raw, "generation"))
        .transpose()?
        .map_or(Generation::INITIAL, Generation::new);
    current
        .checked_next()
        .ok_or(PersistenceError::CounterExhausted("generation"))
}

fn open_derived(path: &Path) -> Result<Connection, PersistenceError> {
    open_with_schema(path, &DERIVED_SCHEMA)
}

const fn is_old_derived_schema(error: &PersistenceError) -> bool {
    matches!(
        error,
        PersistenceError::UnsupportedSchema {
            kind: StorageKind::DerivedCache,
            ..
        }
    )
}

fn quarantine(path: &Path) -> Result<(), PersistenceError> {
    let destination = path.with_extension(format!("corrupt-{}.sqlite3", Uuid::now_v7()));
    std::fs::rename(path, &destination).map_err(|source| PersistenceError::QuarantineCache {
        path: path.to_path_buf(),
        source,
    })
}

fn fencing_token(connection: &Connection) -> Result<u64, PersistenceError> {
    let raw = connection.query_row(
        "SELECT value FROM metadata WHERE name = 'fencing_token'",
        [],
        |row| row.get::<_, i64>(0),
    )?;
    from_sql_counter(raw, "fencing token")
}

fn encode_key(key: &CacheKey) -> Result<String, PersistenceError> {
    key.encode().map_err(|source| PersistenceError::Encode {
        kind: StorageKind::DerivedCache,
        source,
    })
}

fn to_sql_counter(value: u64, name: &'static str) -> Result<i64, PersistenceError> {
    i64::try_from(value).map_err(|_| PersistenceError::CounterExhausted(name))
}

fn from_sql_counter(value: i64, name: &'static str) -> Result<u64, PersistenceError> {
    u64::try_from(value).map_err(|_| PersistenceError::CounterExhausted(name))
}
