use rusqlite::{Connection, params};
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::domain::session::{
    Session, SessionContext, SessionError, SessionStatus, StorageBackend,
};

#[derive(Clone)]
pub struct SqliteSessionStorage {
    conn: Arc<Mutex<Connection>>,
}

impl SqliteSessionStorage {
    pub fn new(db_path: impl AsRef<Path>) -> Result<Self, SessionError> {
        let conn = Connection::open(db_path)?;
        let storage = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        storage.init_schema()?;
        Ok(storage)
    }

    pub fn in_memory() -> Result<Self, SessionError> {
        let conn = Connection::open_in_memory()?;
        let storage = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        storage.init_schema()?;
        Ok(storage)
    }

    fn init_schema(&self) -> Result<(), SessionError> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'Active',
                token_count INTEGER NOT NULL DEFAULT 0,
                compaction_count INTEGER NOT NULL DEFAULT 0,
                model_name TEXT NOT NULL,
                total_messages INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS session_contexts (
                session_id TEXT PRIMARY KEY,
                system_prompt TEXT,
                messages TEXT NOT NULL,
                token_count INTEGER NOT NULL DEFAULT 0,
                compression_ratio REAL NOT NULL DEFAULT 1.0,
                FOREIGN KEY (session_id) REFERENCES sessions(id) ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_sessions_updated_at ON sessions(updated_at DESC);
            CREATE INDEX IF NOT EXISTS idx_sessions_status ON sessions(status);
            "#,
        )?;
        Ok(())
    }
}

#[async_trait::async_trait]
impl StorageBackend for SqliteSessionStorage {
    async fn save_session(
        &self,
        session: &Session,
        context: &SessionContext,
    ) -> Result<(), SessionError> {
        let conn = Arc::clone(&self.conn);
        let session = session.clone();
        let context = context.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| SessionError::storage("Mutex poisoned".into()))?;
            let tx = conn.unchecked_transaction().map_err(SessionError::from)?;

            tx.execute(
                r#"INSERT OR REPLACE INTO sessions
                 (id, title, created_at, updated_at, status, token_count, compaction_count, model_name, total_messages)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"#,
                params![
                    session.id,
                    session.title,
                    session.created_at.to_rfc3339(),
                    status_to_string(&session.status),
                    session.token_count as i64,
                    session.compaction_count as i64,
                    session.model_name,
                    session.total_messages as i64,
                ],
            ).map_err(SessionError::from)?;

            let messages_json = serde_json::to_string(&context.messages).map_err(SessionError::from)?;
            tx.execute(
                r#"INSERT OR REPLACE INTO session_contexts
                 (session_id, system_prompt, messages, token_count, compression_ratio)
                 VALUES (?1, ?2, ?3, ?4, ?5)"#,
                params![
                    context.session_id,
                    context.system_prompt,
                    messages_json,
                    context.token_count as i64,
                    context.compression_ratio,
                ],
            ).map_err(SessionError::from)?;

            tx.commit().map_err(SessionError::from)?;
            Ok(())
        }).await.map_err(SessionError::from)?
    }

    async fn load_session(
        &self,
        id: &str,
    ) -> Result<Option<(Session, SessionContext)>, SessionError> {
        let conn = Arc::clone(&self.conn);
        let id = id.to_string();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| SessionError::storage("Mutex poisoned".into()))?;

            let session: Option<Session> = {
                let mut stmt = conn.prepare(
                    r#"SELECT id, title, created_at, updated_at, status, token_count, compaction_count, model_name, total_messages
                     FROM sessions WHERE id = ?1"#,
                ).map_err(SessionError::from)?;

                stmt.query_row(params![&id], |row| {
                    let status_str: String = row.get(4)?;
                    Ok(Session {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        created_at: chrono::DateTime::parse_from_rfc3339(&row.get::<_, String>(2)?)
                            .unwrap()
                            .with_timezone(&chrono::Utc),
                        updated_at: chrono::DateTime::parse_from_rfc3339(&row.get::<_, String>(3)?)
                            .unwrap()
                            .with_timezone(&chrono::Utc),
                        status: string_to_status(&status_str),
                        token_count: row.get::<_, i64>(5)? as usize,
                        compaction_count: row.get::<_, i64>(6)? as u32,
                        model_name: row.get(7)?,
                        total_messages: row.get::<_, i64>(8)? as usize,
                    })
                }).ok()
            };

            let context: Option<SessionContext> = {
                let mut stmt = conn.prepare(
                    r#"SELECT session_id, system_prompt, messages, token_count, compression_ratio
                     FROM session_contexts WHERE session_id = ?1"#,
                ).map_err(SessionError::from)?;

                stmt.query_row(params![&id], |row| {
                    let messages_json: String = row.get(2)?;
                    let messages: Vec<crate::domain::Message> =
                        serde_json::from_str(&messages_json).unwrap_or_default();
                    Ok(SessionContext {
                        session_id: row.get(0)?,
                        system_prompt: row.get(1)?,
                        messages,
                        token_count: row.get::<_, i64>(3)? as usize,
                        compression_ratio: row.get(4)?,
                    })
                }).ok()
            };

            match (session, context) {
                (Some(s), Some(c)) => Ok(Some((s, c))),
                _ => Ok(None),
            }
        }).await.map_err(SessionError::from)?
    }

    async fn delete_session(&self,
        id: &str,
    ) -> Result<(), SessionError> {
        let conn = Arc::clone(&self.conn);
        let id = id.to_string();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| SessionError::storage("Mutex poisoned".into()))?;
            conn.execute(
                "DELETE FROM session_contexts WHERE session_id = ?1",
                params![&id],
            ).map_err(SessionError::from)?;
            conn.execute("DELETE FROM sessions WHERE id = ?1", params![&id])
                .map_err(SessionError::from)?;
            Ok(())
        }).await.map_err(SessionError::from)?
    }

    async fn list_sessions(&self) -> Result<Vec<Session>, SessionError> {
        let conn = Arc::clone(&self.conn);

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| SessionError::storage("Mutex poisoned".into()))?;
            let mut stmt = conn.prepare(
                r#"SELECT id, title, created_at, updated_at, status, token_count, compaction_count, model_name, total_messages
                 FROM sessions ORDER BY updated_at DESC"#,
            ).map_err(SessionError::from)?;

            let sessions = stmt
                .query_map([], |row| {
                    let status_str: String = row.get(4)?;
                    Ok(Session {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        created_at: chrono::DateTime::parse_from_rfc3339(&row.get::<_, String>(2)?)
                            .unwrap()
                            .with_timezone(&chrono::Utc),
                        updated_at: chrono::DateTime::parse_from_rfc3339(&row.get::<_, String>(3)?)
                            .unwrap()
                            .with_timezone(&chrono::Utc),
                        status: string_to_status(&status_str),
                        token_count: row.get::<_, i64>(5)? as usize,
                        compaction_count: row.get::<_, i64>(6)? as u32,
                        model_name: row.get(7)?,
                        total_messages: row.get::<_, i64>(8)? as usize,
                    })
                })?
                .filter_map(|r| r.ok())
                .collect();

            Ok(sessions)
        }).await.map_err(SessionError::from)?
    }

    async fn update_session(&self, session: &Session) -> Result<(), SessionError> {
        let conn = Arc::clone(&self.conn);
        let session = session.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| SessionError::storage("Mutex poisoned".into()))?;
            conn.execute(
                r#"UPDATE sessions SET title = ?1, updated_at = ?2, status = ?3,
                 token_count = ?4, compaction_count = ?5, model_name = ?6, total_messages = ?7
                 WHERE id = ?8"#,
                params![
                    session.title,
                    session.updated_at.to_rfc3339(),
                    status_to_string(&session.status),
                    session.token_count as i64,
                    session.compaction_count as i64,
                    session.model_name,
                    session.total_messages as i64,
                    session.id,
                ],
            ).map_err(SessionError::from)?;
            Ok(())
        }).await.map_err(SessionError::from)?
    }

    async fn list_sessions_paginated(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Session>, SessionError> {
        let conn = Arc::clone(&self.conn);

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| SessionError::storage("Mutex poisoned".into()))?;
            let mut stmt = conn.prepare(
                r#"SELECT id, title, created_at, updated_at, status, token_count, compaction_count, model_name, total_messages
                 FROM sessions ORDER BY updated_at DESC LIMIT ?1 OFFSET ?2"#,
            ).map_err(SessionError::from)?;

            let sessions = stmt
                .query_map(params![limit as i64, offset as i64], |row| {
                    let status_str: String = row.get(4)?;
                    Ok(Session {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        created_at: chrono::DateTime::parse_from_rfc3339(&row.get::<_, String>(2)?)
                            .unwrap()
                            .with_timezone(&chrono::Utc),
                        updated_at: chrono::DateTime::parse_from_rfc3339(&row.get::<_, String>(3)?)
                            .unwrap()
                            .with_timezone(&chrono::Utc),
                        status: string_to_status(&status_str),
                        token_count: row.get::<_, i64>(5)? as usize,
                        compaction_count: row.get::<_, i64>(6)? as u32,
                        model_name: row.get(7)?,
                        total_messages: row.get::<_, i64>(8)? as usize,
                    })
                })?
                .filter_map(|r| r.ok())
                .collect();

            Ok(sessions)
        }).await.map_err(SessionError::from)?
    }

    fn get_storage_type(&self) -> &'static str {
        "sqlite"
    }
}

fn status_to_string(status: &SessionStatus) -> &'static str {
    match status {
        SessionStatus::Active => "Active",
        SessionStatus::Archived => "Archived",
        SessionStatus::Compacted => "Compacted",
    }
}

fn string_to_status(s: &str) -> SessionStatus {
    match s {
        "Archived" => SessionStatus::Archived,
        "Compacted" => SessionStatus::Compacted,
        _ => SessionStatus::Active,
    }
}
