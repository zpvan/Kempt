mod common;

use common::*;
use kempt_core::diary::{DiaryUpsertInput, MAX_DIARY_IMPORT_ITEMS};
use kempt_core::repository::{DiaryRepository, TaskRepository};
use kempt_storage::{Database, SqliteRepository};

fn input(date: &str, content: &str) -> DiaryUpsertInput {
    DiaryUpsertInput {
        date: date.to_string(),
        content: content.to_string(),
    }
}

fn new_repo() -> (tempfile::TempDir, SqliteRepository) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("kempt.db")).unwrap();
    db.migrate().unwrap();
    (dir, SqliteRepository::new(db))
}

#[test]
fn sqlite_upsert_is_one_per_date_and_preserves_created_at() {
    let (_dir, repo) = new_repo();
    let first = repo
        .upsert_diary("admin", "2026-12-30", "旧内容", 1_000)
        .unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].created_at, 1_000);
    assert_eq!(first[0].updated_at, 1_000);

    let second = repo
        .upsert_diary("admin", "2026-12-30", "新内容", 2_000)
        .unwrap();
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].content, "新内容");
    assert_eq!(second[0].created_at, 1_000);
    assert_eq!(second[0].updated_at, 2_000);

    repo.upsert_diary("admin", "2026-12-01", "月初", 3_000)
        .unwrap();
    let listed = repo.list_diaries("admin").unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].date, "2026-12-01");
    assert_eq!(listed[1].date, "2026-12-30");

    let after_delete = repo.delete_diary("admin", "2026-12-01").unwrap();
    assert_eq!(after_delete.len(), 1);
    assert_eq!(repo.delete_diary("admin", "2026-12-01").unwrap().len(), 1);
}

#[test]
fn sqlite_diaries_are_isolated_per_workspace_and_cascade_on_user_delete() {
    let (_dir, repo) = new_repo();
    let created = repo.create_user("Second").unwrap();
    let other_id = created.user.id;

    repo.upsert_diary("admin", "2026-12-30", "admin 的日记", 1)
        .unwrap();
    repo.upsert_diary(&other_id, "2026-12-30", "Second 的日记", 1)
        .unwrap();

    assert_eq!(
        repo.list_diaries("admin").unwrap()[0].content,
        "admin 的日记"
    );
    assert_eq!(
        repo.list_diaries(&other_id).unwrap()[0].content,
        "Second 的日记"
    );
    assert!(repo.list_diaries("nonexistent-user").unwrap().is_empty());

    repo.delete_user(&other_id).unwrap();
    assert!(repo.list_diaries(&other_id).unwrap().is_empty());
    assert_eq!(repo.list_diaries("admin").unwrap().len(), 1);
}

#[test]
fn sqlite_import_merges_in_transaction_and_is_idempotent() {
    let (_dir, repo) = new_repo();
    repo.upsert_diary("admin", "2026-12-30", "已有 A", 100)
        .unwrap();

    let first = repo
        .import_diaries(
            "admin",
            &[
                input("2026-12-30", "已有 A\n新增 B"),
                input("2026-12-29", "新一天 X"),
                input("2026-12-31", "  \n "),
            ],
            200,
        )
        .unwrap();
    assert_eq!((first.added, first.merged), (1, 1));
    assert_eq!(first.diaries.len(), 2);
    assert_eq!(first.diaries[1].date, "2026-12-30");
    assert_eq!(first.diaries[1].content, "已有 A\n新增 B");
    assert_eq!(first.diaries[1].created_at, 100);
    assert_eq!(first.diaries[1].updated_at, 200);

    let second = repo
        .import_diaries(
            "admin",
            &[
                input("2026-12-30", "已有 A\n新增 B"),
                input("2026-12-29", "新一天 X"),
            ],
            300,
        )
        .unwrap();
    assert_eq!((second.added, second.merged), (0, 0));
    assert_eq!(second.diaries, first.diaries);
}

#[test]
fn service_with_sqlite_rejects_invalid_batch_atomically() {
    let fixture = Fixture::new();
    let batch = vec![input("2026-12-01", "good"), input("2026-02-30", "bad date")];
    assert!(fixture.service.import_diaries("admin", batch).is_err());
    assert!(fixture.service.list_diaries("admin").unwrap().is_empty());

    let huge = vec![input("2026-12-01", "x"); MAX_DIARY_IMPORT_ITEMS + 1];
    assert!(fixture.service.import_diaries("admin", huge).is_err());
    assert!(fixture.service.list_diaries("admin").unwrap().is_empty());
}
