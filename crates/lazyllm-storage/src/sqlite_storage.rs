use rusqlite::{Connection, params};
use std::path::Path;
use std::sync::{Arc, Mutex};

use lazyllm_core::session::{
    Session, SessionContext, SessionError, SessionStatus, StorageBackend,
};

#[derive(Clone)]
pub struct SqliteSessionStorage {
    conn: Arc<Mutex<Connection>>,
    workspace_filter: Arc<Mutex<Option<String>>>,
}

impl SqliteSessionStorage {
    pub fn new(db_path: impl AsRef<Path>) -> Result<Self, SessionError> {
        let conn = Connection::open(db_path)?;
        let storage = Self {
            conn: Arc::new(Mutex::new(conn)),
            workspace_filter: Arc::new(Mutex::new(None)),
        };
        storage.init_schema()?;
        Ok(storage)
    }

    pub fn in_memory() -> Result<Self, SessionError> {
        let conn = Connection::open_in_memory()?;
        let storage = Self {
            conn: Arc::new(Mutex::new(conn)),
            workspace_filter: Arc::new(Mutex::new(None)),
        };
        storage.init_schema()?;
        Ok(storage)
    }

    fn init_schema(&self) -> Result<(), SessionError> {
        let conn = self.conn.lock().expect("Mutex poisoned");

        // Drop triggers that may exist from older versions — they cause
        // "SQL logic error" when the FTS index fails on large documents.
        // We now index into FTS manually in save_session() with error recovery.
        for trigger in &["fts_insert", "fts_update", "fts_delete"] {
            let _ = conn.execute(
                &format!("DROP TRIGGER IF EXISTS {}", trigger),
                [],
            );
        }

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
                model_provider TEXT NOT NULL DEFAULT 'Ollama',
                total_messages INTEGER NOT NULL DEFAULT 0,
                workspace_path TEXT NOT NULL DEFAULT '',
                checkpoint_interval INTEGER NOT NULL DEFAULT 10,
                messages_since_checkpoint INTEGER NOT NULL DEFAULT 0
            );

            -- User profiles: one per workspace
            CREATE TABLE IF NOT EXISTS user_profiles (
                workspace TEXT PRIMARY KEY,
                profile_json TEXT NOT NULL DEFAULT '{}',
                updated_at TEXT NOT NULL DEFAULT ''
            );

            -- Smart checkpoints: message-range summaries for RAG
            CREATE TABLE IF NOT EXISTS checkpoints (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL,
                workspace TEXT NOT NULL DEFAULT '',
                checkpoint_index INTEGER NOT NULL,
                summary TEXT NOT NULL DEFAULT '',
                messages_start INTEGER NOT NULL DEFAULT 0,
                messages_end INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                FOREIGN KEY (session_id) REFERENCES sessions(id) ON DELETE CASCADE
            );
            CREATE INDEX IF NOT EXISTS idx_checkpoints_session ON checkpoints(session_id);
            CREATE INDEX IF NOT EXISTS idx_checkpoints_workspace ON checkpoints(workspace);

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

            -- FTS5 virtual table for full-text search over session messages.
            -- No triggers: indexing is done manually in save_session() to avoid
            -- "SQL logic error" when the FTS index fails on large documents.
            CREATE VIRTUAL TABLE IF NOT EXISTS session_messages_fts USING fts5(
                session_id UNINDEXED,
                content,
                content_rowid=rowid,
                tokenize='porter'
            );
            "#,
        )?;

        // Soft migration: add columns to existing sessions tables that predate them.
        let columns: Vec<String> = {
            let mut stmt = conn.prepare("PRAGMA table_info(sessions)")
                .map_err(SessionError::from)?;
            let mapped = stmt.query_map([], |row| row.get::<_, String>(1))
                .map_err(SessionError::from)?;
            mapped.collect::<Result<Vec<_>, _>>()
                .map_err(SessionError::from)?
        };

        if !columns.contains(&"model_provider".to_string()) {
            conn.execute(
                "ALTER TABLE sessions ADD COLUMN model_provider TEXT NOT NULL DEFAULT 'Ollama'",
                [],
            ).map_err(SessionError::from)?;
        }
        if !columns.contains(&"workspace_path".to_string()) {
            conn.execute(
                "ALTER TABLE sessions ADD COLUMN workspace_path TEXT NOT NULL DEFAULT ''",
                [],
            ).map_err(SessionError::from)?;
        }
        if !columns.contains(&"checkpoint_interval".to_string()) {
            conn.execute(
                "ALTER TABLE sessions ADD COLUMN checkpoint_interval INTEGER NOT NULL DEFAULT 10",
                [],
            ).map_err(SessionError::from)?;
        }
        if !columns.contains(&"messages_since_checkpoint".to_string()) {
            conn.execute(
                "ALTER TABLE sessions ADD COLUMN messages_since_checkpoint INTEGER NOT NULL DEFAULT 0",
                [],
            ).map_err(SessionError::from)?;
        }
        if !columns.contains(&"session_type".to_string()) {
            conn.execute(
                "ALTER TABLE sessions ADD COLUMN session_type TEXT NOT NULL DEFAULT 'coding'",
                [],
            ).map_err(SessionError::from)?;
        }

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
                 (id, title, created_at, updated_at, status, token_count, compaction_count, model_name, model_provider, total_messages, workspace_path, checkpoint_interval, messages_since_checkpoint)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"#,
                params![
                    session.id,
                    session.title,
                    session.created_at.to_rfc3339(),
                    session.updated_at.to_rfc3339(),
                    status_to_string(&session.status),
                    session.token_count as i64,
                    session.compaction_count as i64,
                    session.model_name,
                    session.model_provider.clone(),
                    session.total_messages as i64,
                    session.workspace_path.clone(),
                    session.checkpoint_interval as i64,
                    session.messages_since_checkpoint as i64,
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

            // Manually update FTS index — tolerates errors (large docs, bad tokens).
            // This runs AFTER commit so FTS failure never blocks the session save.
            {
                let conn2 = conn;
                let _ = conn2.execute(
                    "DELETE FROM session_messages_fts WHERE session_id = ?1",
                    params![&context.session_id],
                );
                // Truncate content to 10K chars for FTS — enough for search, avoids FTS errors on huge docs
                let fts_content: String = context.messages.iter()
                    .map(|m| m.content())
                    .collect::<Vec<_>>()
                    .join(" ");
                let truncated = if fts_content.len() > 10_000 {
                    &fts_content[..fts_content.ceil_char_boundary(10_000)]
                } else {
                    &fts_content
                };
                let _ = conn2.execute(
                    "INSERT INTO session_messages_fts(session_id, content) VALUES (?1, ?2)",
                    params![&context.session_id, truncated],
                );
            }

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
                    r#"SELECT id, title, created_at, updated_at, status, token_count, compaction_count, model_name, model_provider, total_messages, workspace_path, checkpoint_interval, messages_since_checkpoint, session_type
                     FROM sessions WHERE id = ?1"#,
                ).map_err(SessionError::from)?;

                stmt.query_row(params![&id], |row| {
                    let status_str: String = row.get(4)?;
                    Ok(Session {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        created_at: chrono::DateTime::parse_from_rfc3339(&row.get::<_, String>(2)?)
                            .map(|dt| dt.with_timezone(&chrono::Utc))
                            .unwrap_or_else(|_| chrono::Utc::now()),
                        updated_at: chrono::DateTime::parse_from_rfc3339(&row.get::<_, String>(3)?)
                            .map(|dt| dt.with_timezone(&chrono::Utc))
                            .unwrap_or_else(|_| chrono::Utc::now()),

                        status: string_to_status(&status_str),
                        token_count: row.get::<_, i64>(5)? as usize,
                        compaction_count: row.get::<_, i64>(6)? as u32,
                        model_name: row.get(7)?,
                        model_provider: row.get::<_, String>(8)?.to_string(),
                        total_messages: row.get::<_, i64>(9)? as usize,
                        workspace_path: row.get::<_, String>(10)?,
                        checkpoint_interval: row.get::<_, i64>(11).unwrap_or(10) as usize,
                        messages_since_checkpoint: row.get::<_, i64>(12).unwrap_or(0) as usize,
                        session_type: row.get::<_, String>(13).unwrap_or_else(|_| "coding".to_string()),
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
                    let messages: Vec<lazyllm_core::Message> =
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
            let _ = conn.execute(
                "DELETE FROM session_messages_fts WHERE session_id = ?1",
                params![&id],
            );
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
        let filter: Option<String> = {
            let guard = self.workspace_filter.lock().map_err(|_| SessionError::storage("Mutex poisoned".into()))?;
            guard.clone()
        };

        let sql = if filter.is_some() {
            "SELECT id, title, created_at, updated_at, status, token_count, compaction_count, model_name, model_provider, total_messages, workspace_path, checkpoint_interval, messages_since_checkpoint, session_type FROM sessions WHERE workspace_path = ?1 ORDER BY updated_at DESC"
        } else {
            "SELECT id, title, created_at, updated_at, status, token_count, compaction_count, model_name, model_provider, total_messages, workspace_path, checkpoint_interval, messages_since_checkpoint, session_type FROM sessions ORDER BY updated_at DESC"
        };

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| SessionError::storage("Mutex poisoned".into()))?;
            let mut stmt = conn.prepare(sql).map_err(SessionError::from)?;

            let sessions: Vec<Session> = if let Some(ref ws) = filter {
                stmt.query_map(params![ws], |row| {
                    row_to_session(row)
                })?
                .filter_map(|r| r.ok())
                .collect()
            } else {
                stmt.query_map([], |row| {
                    row_to_session(row)
                })?
                .filter_map(|r| r.ok())
                .collect()
            };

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
                 token_count = ?4, compaction_count = ?5, model_name = ?6, model_provider = ?7, total_messages = ?8, checkpoint_interval = ?9, messages_since_checkpoint = ?10, session_type = ?11
                 WHERE id = ?12"#,
                params![
                    session.title,
                    session.updated_at.to_rfc3339(),
                    status_to_string(&session.status),
                    session.token_count as i64,
                    session.compaction_count as i64,
                    session.model_name,
                    session.model_provider.clone(),
                    session.total_messages as i64,
                    session.checkpoint_interval as i64,
                    session.messages_since_checkpoint as i64,
                    session.session_type.clone(),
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
        let filter: Option<String> = {
            let guard = self.workspace_filter.lock().map_err(|_| SessionError::storage("Mutex poisoned".into()))?;
            guard.clone()
        };

        let (sql, params_list): (&str, Vec<String>) = if let Some(ref ws) = filter {
            (
                "SELECT id, title, created_at, updated_at, status, token_count, compaction_count, model_name, model_provider, total_messages, workspace_path, checkpoint_interval, messages_since_checkpoint, session_type FROM sessions WHERE workspace_path = ?1 ORDER BY updated_at DESC LIMIT ?2 OFFSET ?3",
                vec![ws.clone()],
            )
        } else {
            (
                "SELECT id, title, created_at, updated_at, status, token_count, compaction_count, model_name, model_provider, total_messages, workspace_path, checkpoint_interval, messages_since_checkpoint, session_type FROM sessions ORDER BY updated_at DESC LIMIT ?1 OFFSET ?2",
                Vec::new(),
            )
        };

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| SessionError::storage("Mutex poisoned".into()))?;
            let mut stmt = conn.prepare(sql).map_err(SessionError::from)?;

            let sessions: Vec<Session> = if filter.is_some() {
                stmt.query_map(rusqlite::params![params_list[0].clone(), limit as i64, offset as i64], |row| {
                    row_to_session(row)
                })?
                .filter_map(|r| r.ok())
                .collect()
            } else {
                stmt.query_map(params![limit as i64, offset as i64], |row| {
                    row_to_session(row)
                })?
                .filter_map(|r| r.ok())
                .collect()
            };

            Ok(sessions)
        }).await.map_err(SessionError::from)?
    }

    fn set_workspace_filter(&self, workspace: Option<String>) {
        if let Ok(mut guard) = self.workspace_filter.lock() {
            *guard = workspace;
        }
    }

    fn get_storage_type(&self) -> &'static str {
        "sqlite"
    }
}

fn row_to_session(row: &rusqlite::Row) -> Result<Session, rusqlite::Error> {
    let status_str: String = row.get(4)?;
    Ok(Session {
        id: row.get(0)?,
        title: row.get(1)?,
        created_at: chrono::DateTime::parse_from_rfc3339(&row.get::<_, String>(2)?)
            .map(|dt| dt.with_timezone(&chrono::Utc))
            .unwrap_or_else(|_| chrono::Utc::now()),
        updated_at: chrono::DateTime::parse_from_rfc3339(&row.get::<_, String>(3)?)
            .map(|dt| dt.with_timezone(&chrono::Utc))
            .unwrap_or_else(|_| chrono::Utc::now()),

        status: string_to_status(&status_str),
        token_count: row.get::<_, i64>(5)? as usize,
        compaction_count: row.get::<_, i64>(6)? as u32,
        model_name: row.get(7)?,
        model_provider: row.get::<_, String>(8)?,
        total_messages: row.get::<_, i64>(9)? as usize,
        workspace_path: row.get::<_, String>(10)?,
        checkpoint_interval: row.get::<_, i64>(11).unwrap_or(10) as usize,
        messages_since_checkpoint: row.get::<_, i64>(12).unwrap_or(0) as usize,
        session_type: row.get::<_, String>(13).unwrap_or_else(|_| "coding".to_string()),
    })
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
