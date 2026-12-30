use kempt_core::{
    diary::{
        merge_diary_content, non_empty_diary_lines, DiaryEntry, DiaryImportSummary,
        DiaryUpsertInput,
    },
    error::AppError,
    repository::DiaryRepository,
};
use rusqlite::{params, Connection, OptionalExtension};

use crate::SqliteRepository;

fn storage_err(error: rusqlite::Error) -> AppError {
    AppError::Storage(error.to_string())
}

fn diary_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DiaryEntry> {
    Ok(DiaryEntry {
        date: row.get(0)?,
        content: row.get(1)?,
        created_at: row.get(2)?,
        updated_at: row.get(3)?,
    })
}

fn query_diaries(conn: &Connection, user_id: &str) -> Result<Vec<DiaryEntry>, AppError> {
    let mut stmt = conn
        .prepare(
            "SELECT date, content, created_at, updated_at FROM diary_entries WHERE user_id = ?1 ORDER BY date ASC",
        )
        .map_err(storage_err)?;
    let entries = stmt
        .query_map([user_id], diary_from_row)
        .map_err(storage_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(storage_err)?;
    Ok(entries)
}

impl DiaryRepository for SqliteRepository {
    fn list_diaries(&self, user_id: &str) -> Result<Vec<DiaryEntry>, AppError> {
        query_diaries(&self.database().conn(), user_id)
    }

    fn upsert_diary(
        &self,
        user_id: &str,
        date: &str,
        content: &str,
        now_ms: i64,
    ) -> Result<Vec<DiaryEntry>, AppError> {
        let conn = self.database().conn();
        conn.execute(
            "INSERT INTO diary_entries (user_id, date, content, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(user_id, date) DO UPDATE SET content = excluded.content, updated_at = excluded.updated_at",
            params![user_id, date, content, now_ms],
        )
        .map_err(storage_err)?;
        drop(conn);
        self.list_diaries(user_id)
    }

    fn delete_diary(&self, user_id: &str, date: &str) -> Result<Vec<DiaryEntry>, AppError> {
        let conn = self.database().conn();
        conn.execute(
            "DELETE FROM diary_entries WHERE user_id = ?1 AND date = ?2",
            params![user_id, date],
        )
        .map_err(storage_err)?;
        drop(conn);
        self.list_diaries(user_id)
    }

    fn import_diaries(
        &self,
        user_id: &str,
        entries: &[DiaryUpsertInput],
        now_ms: i64,
    ) -> Result<DiaryImportSummary, AppError> {
        let (added, merged) = {
            let mut conn = self.database().conn();
            let tx = conn.transaction().map_err(storage_err)?;
            let mut added = 0usize;
            let mut merged = 0usize;
            for entry in entries {
                let lines = non_empty_diary_lines(&entry.content);
                if lines.is_empty() {
                    continue;
                }
                let existing: Option<String> = tx
                    .query_row(
                        "SELECT content FROM diary_entries WHERE user_id = ?1 AND date = ?2",
                        params![user_id, entry.date],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(storage_err)?;
                match existing {
                    None => {
                        tx.execute(
                            "INSERT INTO diary_entries (user_id, date, content, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
                            params![user_id, entry.date, lines.join("\n"), now_ms],
                        )
                        .map_err(storage_err)?;
                        added += 1;
                    }
                    Some(current) => {
                        if let Some(next_content) = merge_diary_content(&current, &entry.content) {
                            tx.execute(
                                "UPDATE diary_entries SET content = ?3, updated_at = ?4 WHERE user_id = ?1 AND date = ?2",
                                params![user_id, entry.date, next_content, now_ms],
                            )
                            .map_err(storage_err)?;
                            merged += 1;
                        }
                    }
                }
            }
            tx.commit().map_err(storage_err)?;
            (added, merged)
        };
        let diaries = self.list_diaries(user_id)?;
        Ok(DiaryImportSummary {
            added,
            merged,
            diaries,
        })
    }
}
