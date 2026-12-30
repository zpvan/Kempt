mod common;

use common::*;
use kempt_core::dispatch::dispatch;
use serde_json::json;

#[tokio::test]
async fn dispatch_uses_public_method_names() {
    let fixture = Fixture::new();
    let result = dispatch(&fixture.service, "task.list", json!({"userId":"admin"}))
        .await
        .unwrap();
    assert_eq!(result, json!([]));
    let error = dispatch(&fixture.service, "task.unknown", json!({}))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "NOT_FOUND");
}

#[tokio::test]
async fn dispatch_validates_payload_and_returns_camel_case_tasks() {
    let fixture = Fixture::new();
    let error = dispatch(&fixture.service, "task.upsert", json!({"userId":"admin"}))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "VALIDATION");
    let result = dispatch(&fixture.service, "task.upsert", json!({
        "userId":"admin",
        "task": {
            "id":"task-1","title":"Task","description":"","project":"Project","status":"todo","priority":"medium",
            "startDate":"2026-01-01","dueDate":"2026-01-02","progress":0,"position":0,"createdAt":1,"logs":[],"checklist":[]
        }
    })).await.unwrap();
    assert_eq!(result[0]["createdAt"], 1);
    assert!(result[0].get("created_at").is_none());
}

#[tokio::test]
async fn dispatch_handles_diary_crud_and_import_merge() {
    let fixture = Fixture::new();
    let listed = dispatch(&fixture.service, "diary.list", json!({"userId":"admin"}))
        .await
        .unwrap();
    assert_eq!(listed, json!([]));

    let upserted = dispatch(
        &fixture.service,
        "diary.upsert",
        json!({"userId":"admin","entry":{"date":"2026-12-30","content":"第一条"}}),
    )
    .await
    .unwrap();
    assert_eq!(upserted[0]["date"], "2026-12-30");
    assert_eq!(upserted[0]["content"], "第一条");
    assert!(upserted[0].get("createdAt").is_some());

    let imported = dispatch(
        &fixture.service,
        "diary.import",
        json!({"userId":"admin","entries":[{"date":"2026-12-30","content":"第一条\n新增行"},{"date":"2026-12-29","content":"前一天"}]}),
    )
    .await
    .unwrap();
    assert_eq!(imported["added"], 1);
    assert_eq!(imported["merged"], 1);
    assert_eq!(imported["diaries"][1]["content"], "第一条\n新增行");

    let bad = dispatch(
        &fixture.service,
        "diary.upsert",
        json!({"userId":"admin","entry":{"date":"2026-02-30","content":"x"}}),
    )
    .await
    .unwrap_err();
    assert_eq!(bad.code(), "VALIDATION");

    let missing = dispatch(&fixture.service, "diary.upsert", json!({"userId":"admin"}))
        .await
        .unwrap_err();
    assert_eq!(missing.code(), "VALIDATION");

    let after_delete = dispatch(
        &fixture.service,
        "diary.delete",
        json!({"userId":"admin","date":"2026-12-30"}),
    )
    .await
    .unwrap();
    assert_eq!(after_delete.as_array().unwrap().len(), 1);
    assert_eq!(after_delete[0]["date"], "2026-12-29");
}
