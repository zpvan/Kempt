use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use ts_rs::TS;

use crate::error::AppError;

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
