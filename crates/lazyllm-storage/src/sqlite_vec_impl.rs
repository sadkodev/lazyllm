use crate::types::{SearchResult, VectorStore};
use rusqlite::params;
use std::sync::Mutex;

pub struct SqliteVecStore {
    conn: Mutex<rusqlite::Connection>,
}

impl SqliteVecStore {
    pub fn new(db_path: &std::path::Path) -> Result<Self, String> {
        let conn = rusqlite::Connection::open(db_path).map_err(|e| e.to_string())?;
        conn.execute_batch(
            r"
            CREATE TABLE IF NOT EXISTS rag_vectors (
                id TEXT PRIMARY KEY,
                text TEXT NOT NULL,
                embedding BLOB NOT NULL,
                metadata TEXT NOT NULL DEFAULT '',
                workspace TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_rag_workspace ON rag_vectors(workspace);
            ",
        ).map_err(|e| e.to_string())?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    fn serialize(embedding: &[f32]) -> Vec<u8> {
        embedding.iter().flat_map(|f| f.to_le_bytes()).collect()
    }

    fn deserialize(bytes: &[u8]) -> Result<Vec<f32>, String> {
        if !bytes.len().is_multiple_of(4) {
            return Err("Invalid embedding blob length".into());
        }
        Ok(bytes.as_chunks::<4>().0.iter()
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect())
    }

    fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
        let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
        let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
        let norm_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm_a == 0.0 || norm_b == 0.0 {
            return 0.0;
        }
        dot / (norm_a * norm_b)
    }
}

impl VectorStore for SqliteVecStore {
    fn insert(
        &mut self,
        id: &str,
        text: &str,
        embedding: Vec<f32>,
        metadata: &str,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "Mutex poisoned".to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO rag_vectors (id, text, embedding, metadata, workspace) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, text, Self::serialize(&embedding), metadata, ""],
        ).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn search(
        &self,
        query_embedding: &[f32],
        k: usize,
    ) -> Result<Vec<SearchResult>, String> {
        let conn = self.conn.lock().map_err(|_| "Mutex poisoned".to_string())?;
        let mut stmt = conn.prepare(
            "SELECT id, text, embedding, metadata FROM rag_vectors"
        ).map_err(|e| e.to_string())?;

        let rows = stmt.query_map([], |row| {
            let embedding_blob: Vec<u8> = row.get(2)?;
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                embedding_blob,
                row.get::<_, String>(3)?,
            ))
        }).map_err(|e| e.to_string())?;

        let mut results: Vec<(SearchResult, f32)> = Vec::new();
        for row in rows {
            let (id, text, blob, metadata) = row.map_err(|e| e.to_string())?;
            let emb = Self::deserialize(&blob)?;
            let score = Self::cosine_similarity(query_embedding, &emb);
            results.push((
                SearchResult { id, text, metadata, score },
                score,
            ));
        }

        results.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        Ok(results.into_iter().take(k).map(|(r, _)| r).collect())
    }

    fn clear_workspace(&mut self,
        workspace: &str,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "Mutex poisoned".to_string())?;
        conn.execute(
            "DELETE FROM rag_vectors WHERE workspace = ?1",
            params![workspace],
        ).map_err(|e| e.to_string())?;
        Ok(())
    }
}
