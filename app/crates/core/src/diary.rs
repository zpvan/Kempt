use chrono::{NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use ts_rs::TS;

use crate::{error::AppError, repository::DiaryRepository, service::AppService};

pub const MAX_DIARY_CONTENT_CHARS: usize = 20_000;
pub const MAX_DIARY_IMPORT_ITEMS: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../../contracts/generated/",
    rename_all = "camelCase"
)]
pub struct DiaryEntry {
    pub date: String,
    pub content: String,
    #[ts(type = "number")]
    pub created_at: i64,
    #[ts(type = "number")]
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiaryUpsertInput {
    pub date: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../../contracts/generated/",
    rename_all = "camelCase"
)]
pub struct DiaryImportSummary {
    #[ts(type = "number")]
    pub added: usize,
    #[ts(type = "number")]
    pub merged: usize,
    pub diaries: Vec<DiaryEntry>,
}

pub fn validate_diary_date(value: &str) -> Result<(), AppError> {
    let bytes = value.as_bytes();
    let valid_shape = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && (0..bytes.len()).all(|i| i == 4 || i == 7 || bytes[i].is_ascii_digit());
    if !valid_shape {
        return Err(AppError::Validation(
            "Invalid diary date, expected YYYY-MM-DD".into(),
        ));
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| {
        AppError::Validation("Invalid diary date, expected a real calendar date".into())
    })?;
    Ok(())
}

pub fn normalize_diary_content(value: &str) -> String {
    value.replace("\r\n", "\n").trim().to_string()
}

pub fn validate_diary_content(normalized: &str) -> Result<(), AppError> {
    let length = normalized.chars().count();
    if length == 0 || length > MAX_DIARY_CONTENT_CHARS {
        return Err(AppError::Validation(
            "Diary content must contain 1 to 20,000 characters".into(),
        ));
    }
    Ok(())
}

pub fn non_empty_diary_lines(content: &str) -> Vec<String> {
    content
        .replace("\r\n", "\n")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_string)
        .collect()
}

pub fn merge_diary_content(existing: &str, incoming: &str) -> Option<String> {
    let mut keys: HashSet<String> = non_empty_diary_lines(existing)
        .into_iter()
        .map(|line| line.trim().to_string())
        .collect();
    let mut appended: Vec<String> = Vec::new();
    for line in non_empty_diary_lines(incoming) {
        if keys.insert(line.trim().to_string()) {
            appended.push(line);
        }
    }
    if appended.is_empty() {
        None
    } else if existing.trim().is_empty() {
        Some(appended.join("\n"))
    } else {
        Some(format!("{}\n{}", existing.trim_end(), appended.join("\n")))
    }
}

impl<R: DiaryRepository> AppService<R> {
    pub fn list_diaries(&self, user_id: &str) -> Result<Vec<DiaryEntry>, AppError> {
        self.repository.list_diaries(user_id)
    }

    pub fn upsert_diary(
        &self,
        user_id: &str,
        entry: DiaryUpsertInput,
    ) -> Result<Vec<DiaryEntry>, AppError> {
        validate_diary_date(&entry.date)?;
        let content = normalize_diary_content(&entry.content);
        validate_diary_content(&content)?;
        let now_ms = Utc::now().timestamp_millis();
        self.repository
            .upsert_diary(user_id, &entry.date, &content, now_ms)
    }

    pub fn delete_diary(&self, user_id: &str, date: &str) -> Result<Vec<DiaryEntry>, AppError> {
        validate_diary_date(date)?;
        self.repository.delete_diary(user_id, date)
    }

    pub fn import_diaries(
        &self,
        user_id: &str,
        entries: Vec<DiaryUpsertInput>,
    ) -> Result<DiaryImportSummary, AppError> {
        if entries.len() > MAX_DIARY_IMPORT_ITEMS {
            return Err(AppError::Validation(format!(
                "Cannot import more than {MAX_DIARY_IMPORT_ITEMS} diary entries at once"
            )));
        }
        let mut cleaned = Vec::with_capacity(entries.len());
        for entry in entries {
            let content = normalize_diary_content(&entry.content);
            if content.is_empty() {
                continue;
            }
            validate_diary_date(&entry.date)?;
            validate_diary_content(&content)?;
            cleaned.push(DiaryUpsertInput {
                date: entry.date,
                content,
            });
        }
        if cleaned.is_empty() {
            return Ok(DiaryImportSummary {
                added: 0,
                merged: 0,
                diaries: self.repository.list_diaries(user_id)?,
            });
        }
        let now_ms = Utc::now().timestamp_millis();
        self.repository.import_diaries(user_id, &cleaned, now_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_real_calendar_dates() {
        assert!(validate_diary_date("2028-02-29").is_ok());
        assert!(validate_diary_date("2026-12-30").is_ok());
        for bad in [
            "2026-02-30",
            "2027-02-29",
            "2026-13-01",
            "2026-00-10",
            "2026-1-01",
            "2026-01-1",
            "",
        ] {
            assert_eq!(
                validate_diary_date(bad).unwrap_err().code(),
                "VALIDATION",
                "should reject {bad}"
            );
        }
    }

    #[test]
    fn normalizes_and_validates_content() {
        assert_eq!(
            normalize_diary_content("  hello\r\nworld  "),
            "hello\nworld"
        );
        assert!(validate_diary_content("hello").is_ok());
        assert!(validate_diary_content("").is_err());
        assert!(validate_diary_content(&"字".repeat(20_001)).is_err());
        assert!(validate_diary_content(&"字".repeat(20_000)).is_ok());
    }

    #[test]
    fn merges_by_appending_new_non_empty_lines_without_duplicates() {
        assert_eq!(
            merge_diary_content(
                "第一行\n已有第二行",
                "已有第二行\n\n新增第三行\n  新增第四行  "
            ),
            Some("第一行\n已有第二行\n新增第三行\n  新增第四行  ".to_string())
        );
        assert_eq!(merge_diary_content("第一行", "第一行\n\n"), None);
        assert_eq!(
            merge_diary_content("A", "B\nB\nC"),
            Some("A\nB\nC".to_string())
        );
        assert_eq!(merge_diary_content("", "X\nY"), Some("X\nY".to_string()));
        let once = merge_diary_content("A", "B\nC").unwrap();
        assert_eq!(merge_diary_content(&once, "B\nC"), None);
    }

    #[test]
    fn exports_camel_case_diary_json() {
        let entry = DiaryEntry {
            date: "2026-12-30".into(),
            content: "done".into(),
            created_at: 10,
            updated_at: 20,
        };
        let value = serde_json::to_value(entry).unwrap();
        assert_eq!(value["createdAt"], 10);
        assert!(value.get("created_at").is_none());
    }
}

#[cfg(test)]
mod service_tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct MemoryRepo {
        rows: Mutex<Vec<DiaryEntry>>,
    }

    impl DiaryRepository for MemoryRepo {
        fn list_diaries(&self, _user_id: &str) -> Result<Vec<DiaryEntry>, AppError> {
            let mut rows = self.rows.lock().unwrap().clone();
            rows.sort_by(|a, b| a.date.cmp(&b.date));
            Ok(rows)
        }

        fn upsert_diary(
            &self,
            _user_id: &str,
            date: &str,
            content: &str,
            now_ms: i64,
        ) -> Result<Vec<DiaryEntry>, AppError> {
            let mut rows = self.rows.lock().unwrap();
            if let Some(row) = rows.iter_mut().find(|row| row.date == date) {
                row.content = content.to_string();
                row.updated_at = now_ms;
            } else {
                rows.push(DiaryEntry {
                    date: date.to_string(),
                    content: content.to_string(),
                    created_at: now_ms,
                    updated_at: now_ms,
                });
            }
            drop(rows);
            self.list_diaries("")
        }

        fn delete_diary(&self, _user_id: &str, date: &str) -> Result<Vec<DiaryEntry>, AppError> {
            self.rows.lock().unwrap().retain(|row| row.date != date);
            self.list_diaries("")
        }

        fn import_diaries(
            &self,
            _user_id: &str,
            entries: &[DiaryUpsertInput],
            now_ms: i64,
        ) -> Result<DiaryImportSummary, AppError> {
            let mut added = 0;
            let mut merged = 0;
            for entry in entries {
                let current = self
                    .rows
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|row| row.date == entry.date)
                    .map(|row| row.content.clone());
                match current {
                    None => {
                        if let Some(merged_text) = merge_diary_content("", &entry.content) {
                            self.upsert_diary("", &entry.date, &merged_text, now_ms)?;
                            added += 1;
                        }
                    }
                    Some(existing) => {
                        if let Some(next) = merge_diary_content(&existing, &entry.content) {
                            self.upsert_diary("", &entry.date, &next, now_ms)?;
                            merged += 1;
                        }
                    }
                }
            }
            Ok(DiaryImportSummary {
                added,
                merged,
                diaries: self.list_diaries("")?,
            })
        }
    }

    fn make_service() -> AppService<MemoryRepo> {
        AppService {
            repository: Arc::new(MemoryRepo::default()),
            secrets: None,
            catalog: None,
            kimi_oauth_client: Arc::new(crate::oauth::ReqwestKimiOAuthClient::new()),
            minimax_oauth_client: Arc::new(crate::oauth::ReqwestMiniMaxOAuthClient::new()),
            oauth_sessions: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    fn input(date: &str, content: &str) -> DiaryUpsertInput {
        DiaryUpsertInput {
            date: date.to_string(),
            content: content.to_string(),
        }
    }

    #[test]
    fn service_upsert_trims_normalizes_and_updates_without_duplicating() {
        let service = make_service();
        let first = service
            .upsert_diary("admin", input("2026-12-30", "  第一版\r\n第二行  "))
            .unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].content, "第一版\n第二行");
        let second = service
            .upsert_diary("admin", input("2026-12-30", "改后的正文"))
            .unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].content, "改后的正文");
        assert_eq!(second[0].created_at, first[0].created_at);
        assert!(second[0].updated_at >= first[0].updated_at);
        service.delete_diary("admin", "2026-12-30").unwrap();
        assert!(service.list_diaries("admin").unwrap().is_empty());
        assert!(service
            .delete_diary("admin", "2026-12-30")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn service_validates_inputs_before_touching_repository() {
        let service = make_service();
        for bad in [
            input("2026-02-30", "ok"),
            input("2026-12-30", "   "),
            input("2026-12-30", &"a".repeat(20_001)),
        ] {
            assert_eq!(
                service.upsert_diary("admin", bad).unwrap_err().code(),
                "VALIDATION"
            );
        }
        assert!(service.list_diaries("admin").unwrap().is_empty());
    }

    #[test]
    fn service_import_skips_blank_deduplicates_and_is_atomic_on_invalid_batch() {
        let service = make_service();
        let batch = vec![
            input("2026-12-29", "   \n "),
            input("2026-12-30", "A\nB"),
            input("2026-12-30", "B\nC"),
        ];
        let first = service.import_diaries("admin", batch.clone()).unwrap();
        assert_eq!((first.added, first.merged), (1, 1));
        assert_eq!(first.diaries.len(), 1);
        assert_eq!(first.diaries[0].content, "A\nB\nC");

        let again = service.import_diaries("admin", batch).unwrap();
        assert_eq!((again.added, again.merged), (0, 0));
        assert_eq!(again.diaries, first.diaries);

        let invalid_batch = vec![input("2026-12-31", "D"), input("2026-02-30", "E")];
        assert_eq!(
            service
                .import_diaries("admin", invalid_batch)
                .unwrap_err()
                .code(),
            "VALIDATION"
        );
        assert_eq!(service.list_diaries("admin").unwrap(), first.diaries);

        let too_many = vec![input("2026-12-30", "x"); MAX_DIARY_IMPORT_ITEMS + 1];
        assert_eq!(
            service
                .import_diaries("admin", too_many)
                .unwrap_err()
                .code(),
            "VALIDATION"
        );
        assert_eq!(service.list_diaries("admin").unwrap(), first.diaries);

        let blank_only = service
            .import_diaries("admin", vec![input("2026-12-31", " \n ")])
            .unwrap();
        assert_eq!((blank_only.added, blank_only.merged), (0, 0));
        assert_eq!(blank_only.diaries.len(), 1);
    }
}
