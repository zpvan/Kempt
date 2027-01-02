mod assistant;
mod backup;
mod chat;
mod diary;
mod repository;
mod secrets;

pub use repository::SqliteRepository;
pub use secrets::KeyringSecretStore;

use kempt_core::error::AppError;
use rusqlite::Connection;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::Duration,
};

pub struct Database {
    conn: Mutex<Connection>,
    backup_dir: PathBuf,
    existed_before_open: bool,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self, AppError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| AppError::Storage(e.to_string()))?;
        }
        let existed_before_open = path.exists();
        let backup_dir = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("backups");
        let conn = Connection::open(path).map_err(|e| AppError::Storage(e.to_string()))?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|e| AppError::Storage(e.to_string()))?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|e| AppError::Storage(e.to_string()))?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| AppError::Storage(e.to_string()))?;
        Ok(Self {
            conn: Mutex::new(conn),
            backup_dir,
            existed_before_open,
        })
    }

    pub fn migrate(&self) -> Result<(), AppError> {
        let version: i64 = self
            .conn()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| AppError::Storage(e.to_string()))?;
        if !(0..=4).contains(&version) {
            return Err(AppError::Storage(format!(
                "Unsupported database schema version: {version}"
            )));
        }
        if (version == 0 && self.existed_before_open) || (1..=3).contains(&version) {
            self.backup_to()?;
        }
        let mut conn = self.conn();
        let tx = conn
            .transaction()
            .map_err(|e| AppError::Storage(e.to_string()))?;
        if version == 0 {
            tx.execute_batch(include_str!("../../../migrations/0001_init.sql"))
                .map_err(|e| AppError::Storage(e.to_string()))?;
        }
        if version <= 1 {
            tx.execute_batch(include_str!("../../../migrations/0002_diaries.sql"))
                .map_err(|e| AppError::Storage(e.to_string()))?;
            tx.pragma_update(None, "user_version", 2)
                .map_err(|e| AppError::Storage(e.to_string()))?;
        }
        if version <= 2 {
            tx.execute_batch(include_str!("../../../migrations/0003_assistant_auth_method.sql"))
                .map_err(|e| AppError::Storage(e.to_string()))?;
            tx.pragma_update(None, "user_version", 3)
                .map_err(|e| AppError::Storage(e.to_string()))?;
        }
        if version <= 3 {
            tx.execute_batch(include_str!("../../../migrations/0004_assistant_sessions.sql"))
                .map_err(|e| AppError::Storage(e.to_string()))?;
            tx.pragma_update(None, "user_version", 4)
                .map_err(|e| AppError::Storage(e.to_string()))?;
        }
        tx.commit().map_err(|e| AppError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().expect("database mutex poisoned")
    }

    pub fn backup_to(&self) -> Result<PathBuf, AppError> {
        fs::create_dir_all(&self.backup_dir).map_err(|e| AppError::Storage(e.to_string()))?;
        let file_name = format!(
            "auto-backup-{}-{}.db",
            chrono::Utc::now().format("%Y%m%dT%H%M%S%.3fZ"),
            uuid::Uuid::new_v4()
        );
        let destination = self.backup_dir.join(file_name);
        self.conn()
            .execute(
                "VACUUM INTO ?1",
                [&destination.to_string_lossy().to_string()],
            )
            .map_err(|e| AppError::Storage(e.to_string()))?;
        let mut backups = fs::read_dir(&self.backup_dir)
            .map_err(|e| AppError::Storage(e.to_string()))?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|ext| ext == "db"))
            .collect::<Vec<_>>();
        backups.sort();
        let remove_count = backups.len().saturating_sub(10);
        for path in backups.into_iter().take(remove_count) {
            fs::remove_file(path).map_err(|e| AppError::Storage(e.to_string()))?;
        }
        Ok(destination)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_v2_to_v3_adds_auth_method_column_and_backups() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kempt.db");
        let first = Database::open(&path).unwrap();
        {
            let conn = first.conn();
            let init_sql = include_str!("../../../migrations/0001_init.sql");
            let diary_sql = include_str!("../../../migrations/0002_diaries.sql");
            conn.execute_batch(init_sql).unwrap();
            conn.execute_batch(diary_sql).unwrap();
            conn.pragma_update(None, "user_version", 2).unwrap();
            let insert_sql = "INSERT INTO assistant_models (id, provider, name, base_url, model, secret_ref, is_default, created_at) VALUES ('m1', 'kimi', 'Kimi', 'https://api.moonshot.ai/v1', 'k2', '', 1, 1)";
            conn.execute(insert_sql, []).unwrap();
        }
        drop(first);

        let second = Database::open(&path).unwrap();
        second.migrate().unwrap();
        second.migrate().unwrap();

        let version: i64 = {
            let conn = second.conn();
            conn.query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap()
        };
        assert_eq!(version, 4);

        let mode: String = {
            let conn = second.conn();
            conn.query_row("SELECT auth_method FROM assistant_models WHERE id = 'm1'", [], |row| row.get(0)).unwrap()
        };
        assert_eq!(mode, "api_key");

        let backup_dir = dir.path().join("backups");
        let backups = fs::read_dir(&backup_dir).unwrap().count();
        assert_eq!(backups, 1);
    }

    #[test]
    fn migrates_twice_without_losing_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kempt.db");
        let first = Database::open(&path).unwrap();
        first.migrate().unwrap();
        first.conn().execute("INSERT INTO app_users (id, name, is_default, created_at) VALUES ('local', 'Local', 1, 0)", []).unwrap();
        drop(first);
        let second = Database::open(&path).unwrap();
        second.migrate().unwrap();
        assert_eq!(
            second
                .conn()
                .query_row("SELECT COUNT(*) FROM app_users", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            2
        );
        assert_eq!(
            second
                .conn()
                .query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(
            second
                .conn()
                .query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "wal"
        );
        for table in [
            "app_users",
            "work_tasks",
            "task_work_logs",
            "task_checklist_items",
            "assistant_models",
            "assistant_messages",
            "assistant_sessions",
            "assistant_actions",
            "diary_entries",
        ] {
            let exists: i64 = second
                .conn()
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [table],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(exists, 1, "missing table {table}");
        }
        assert_eq!(
            second
                .conn()
                .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            4
        );
    }

    #[test]
    fn migrates_v1_database_to_v2_preserving_rows_and_creating_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kempt.db");
        let first = Database::open(&path).unwrap();
        {
            let conn = first.conn();
            conn.execute_batch(include_str!("../../../migrations/0001_init.sql"))
                .unwrap();
            conn.pragma_update(None, "user_version", 1).unwrap();
            conn.execute(
                "INSERT INTO work_tasks (id, user_id, title, description, project, status, priority, start_date, due_date, progress, position, created_at, updated_at) VALUES ('t1', 'admin', 'Keep me', '', 'P', 'todo', 'medium', '2026-01-01', '2026-01-02', 0, 0, 1, 1)",
                [],
            )
            .unwrap();
        }
        drop(first);

        let second = Database::open(&path).unwrap();
        second.migrate().unwrap();
        second.migrate().unwrap();

        assert_eq!(
            second
                .conn()
                .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            4
        );
        assert_eq!(
            second
                .conn()
                .query_row("SELECT title FROM work_tasks WHERE id = 't1'", [], |r| {
                    r.get::<_, String>(0)
                })
                .unwrap(),
            "Keep me"
        );
        assert_eq!(
            second
                .conn()
                .query_row("SELECT COUNT(*) FROM diary_entries", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        let backup_dir = dir.path().join("backups");
        let backup_files: Vec<_> = fs::read_dir(&backup_dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "db"))
            .collect();
        assert_eq!(
            backup_files.len(),
            1,
            "expected exactly one pre-migration backup"
        );

        let backup_conn = rusqlite::Connection::open(&backup_files[0]).unwrap();
        assert_eq!(
            backup_conn
                .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(
            backup_conn
                .query_row("SELECT title FROM work_tasks WHERE id = 't1'", [], |r| {
                    r.get::<_, String>(0)
                })
                .unwrap(),
            "Keep me"
        );
        assert_eq!(
            backup_conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'diary_entries'",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap(),
            0
        );
    }

    #[test]
    fn rejects_unsupported_schema_versions_without_backup() {
        for bad_version in [99_i64, -1] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("kempt.db");
            let db = Database::open(&path).unwrap();
            db.migrate().unwrap();
            db.conn()
                .pragma_update(None, "user_version", bad_version)
                .unwrap();

            let error = db.migrate().unwrap_err();
            assert!(error
                .to_string()
                .contains("Unsupported database schema version"));
            assert!(!dir.path().join("backups").exists());
        }
    }

    #[test]
    fn migrates_v3_database_to_v4_with_legacy_sessions_and_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kempt.db");
        let first = Database::open(&path).unwrap();
        {
            let conn = first.conn();
            conn.execute_batch(include_str!("../../../migrations/0001_init.sql")).unwrap();
            conn.execute_batch(include_str!("../../../migrations/0002_diaries.sql")).unwrap();
            conn.execute_batch(include_str!("../../../migrations/0003_assistant_auth_method.sql")).unwrap();
            conn.pragma_update(None, "user_version", 3).unwrap();
            conn.execute(
                "INSERT INTO assistant_messages (id, workspace_id, model_id, role, content, created_at) VALUES ('m1', 'admin', NULL, 'user', 'first', 1000)",
                [],
            ).unwrap();
            conn.execute(
                "INSERT INTO assistant_messages (id, workspace_id, model_id, role, content, created_at) VALUES ('m2', 'admin', NULL, 'assistant', 'second', 2000)",
                [],
            ).unwrap();
            conn.execute(
                "INSERT INTO assistant_messages (id, workspace_id, model_id, role, content, created_at) VALUES ('m3', 'admin', NULL, 'user', 'third', 2500)",
                [],
            ).unwrap();
        }
        drop(first);

        let second = Database::open(&path).unwrap();
        second.migrate().unwrap();
        second.migrate().unwrap();
        {
            let conn = second.conn();
            let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            assert_eq!(version, 4);
            let s1: (String, String, i64, i64) = conn.query_row(
                "SELECT id, title, created_at, updated_at FROM assistant_sessions WHERE workspace_id = 'admin'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            ).unwrap();
            assert_eq!(s1.0, "legacy-session-admin");
            assert_eq!(s1.1, "历史会话");
            assert_eq!(s1.2, 1000);
            assert_eq!(s1.3, 2500);
            let count: i64 = conn.query_row("SELECT COUNT(*) FROM assistant_sessions", [], |r| r.get(0)).unwrap();
            assert_eq!(count, 1);
            let null_sid: i64 = conn.query_row("SELECT COUNT(*) FROM assistant_messages WHERE session_id IS NULL", [], |r| r.get(0)).unwrap();
            assert_eq!(null_sid, 0);
            let linked: i64 = conn.query_row("SELECT COUNT(*) FROM assistant_messages WHERE session_id = 'legacy-session-admin'", [], |r| r.get(0)).unwrap();
            assert_eq!(linked, 3);
        }
        let backup_dir = dir.path().join("backups");
        let backups: Vec<_> = fs::read_dir(&backup_dir).unwrap().filter_map(|e| e.ok()).collect();
        assert_eq!(backups.len(), 1);
        let backup_conn = rusqlite::Connection::open(backups[0].path()).unwrap();
        let bver: i64 = backup_conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(bver, 3);
    }

}
