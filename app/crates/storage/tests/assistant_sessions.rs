mod common;

use common::assistant::{sample_model, AssistantFixture};
use kempt_core::chat::{ChatRequest, ChatResult, ChatResponse};
use kempt_core::dispatch::dispatch;

async fn setup_model(fixture: &AssistantFixture) {
    fixture
        .service
        .save_model(sample_model(), Some("secret-value".into()), None)
        .await
        .unwrap();
}

async fn say(fixture: &AssistantFixture, sid: Option<&str>, text: &str) -> ChatResponse {
    fixture.provider.push_chat(ChatResult {
        text: format!("reply:{text}"),
        actions: vec![],
    });
    fixture
        .service
        .chat(ChatRequest {
            workspace_id: "admin".into(),
            model_id: None,
            session_id: sid.map(str::to_string),
            message: text.into(),
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn session_workspace_isolation_and_cross_access_denied() {
    let f = AssistantFixture::new();
    setup_model(&f).await;
    let a = say(&f, None, "alpha topic").await;
    let sid = a.session.id.clone();
    let beta = f.service.create_user("Beta").unwrap().user.id;

    assert_eq!(f.service.list_sessions(&beta).unwrap().len(), 0);
    assert_eq!(f.service.list_sessions("admin").unwrap().len(), 1);
    assert!(f.service.list_messages("admin", None).unwrap().is_empty());
    assert!(f.service.list_actions("admin", None).unwrap().is_empty());

    let e1 = f.service.list_messages(&beta, Some(&sid)).unwrap_err();
    assert_eq!(e1.code(), "NOT_FOUND");
    assert_eq!(
        f.service.list_actions(&beta, Some(&sid)).unwrap_err().code(),
        "NOT_FOUND"
    );
    assert_eq!(
        f.service
            .rename_session(&beta, &sid, "hack")
            .unwrap_err()
            .code(),
        "NOT_FOUND"
    );
    assert_eq!(
        f.service.delete_session(&beta, &sid).unwrap_err().code(),
        "NOT_FOUND"
    );
    let chat_err = f.service.chat(ChatRequest {
        workspace_id: beta.clone(),
        model_id: None,
        session_id: Some(sid.clone()),
        message: "cross".into(),
    }).await.unwrap_err();
    assert_eq!(chat_err.code(), "NOT_FOUND");
    assert_eq!(f.service.list_messages("admin", Some(&sid)).unwrap().len(), 2);
}

#[tokio::test]
async fn draft_first_message_auto_creates_session_with_title_rules() {
    let f = AssistantFixture::new();
    setup_model(&f).await;
    let long = "汉".repeat(25);
    let r1 = say(&f, None, &long).await;
    let expected = format!("{}…", "汉".repeat(24));
    assert_eq!(r1.session.title, expected);
    assert_eq!(r1.session.workspace_id, "admin");
    assert_eq!(r1.text, format!("reply:{long}"));

    let r2 = say(&f, None, "  项目排期  ").await;
    assert_eq!(r2.session.title, "项目排期");
    assert_eq!(f.service.list_sessions("admin").unwrap().len(), 2);
}

#[tokio::test]
async fn rename_keeps_updated_at_and_custom_title_and_validates_input() {
    let f = AssistantFixture::new();
    setup_model(&f).await;
    let a = say(&f, None, "original title").await;
    let sid = a.session.id.clone();
    let renamed = f.service.rename_session("admin", &sid, "  周会纪要  ").unwrap();
    assert_eq!(renamed.title, "周会纪要");
    assert_eq!(renamed.updated_at, a.session.updated_at);

    let _next = say(&f, Some(&sid), "new message here").await;
    let sessions = f.service.list_sessions("admin").unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].title, "周会纪要");

    assert_eq!(
        f.service.rename_session("admin", &sid, "   ").unwrap_err().code(),
        "VALIDATION"
    );
    assert_eq!(
        f.service
            .rename_session("admin", &sid, &"长".repeat(61))
            .unwrap_err()
            .code(),
        "VALIDATION"
    );
}

#[tokio::test]
async fn delete_session_removes_messages_actions_and_keeps_executed_tasks() {
    let f = AssistantFixture::new();
    let pending = f.insert_action("create_task").await;
    let executed_tasks = f.service.execute_action(&pending.id).unwrap();
    assert_eq!(executed_tasks.len(), 1);

    let a_sid = f.service.list_sessions("admin").unwrap()[0].id.clone();
    let b = say(&f, None, "session B message").await;
    let actions_a = f.service.list_actions("admin", Some(&a_sid)).unwrap();
    assert!(!actions_a.is_empty());

    f.service.delete_session("admin", &a_sid).unwrap();

    assert!(f.service.list_messages("admin", Some(&b.session.id)).unwrap().len() == 2);
    let remaining_sessions = f.service.list_sessions("admin").unwrap();
    assert_eq!(remaining_sessions.len(), 1);
    assert_eq!(remaining_sessions[0].id, b.session.id);
    assert_eq!(f.service.list_tasks("admin").unwrap().len(), 1);

    let conn = rusqlite::Connection::open(&f.db_path).unwrap();
    let msg_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM assistant_messages WHERE session_id = ?1",
        [&a_sid],
        |r| r.get(0),
    ).unwrap();
    assert_eq!(msg_count, 0);
    let action_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM assistant_actions WHERE id = ?1",
        [&actions_a[0].id],
        |r| r.get(0),
    ).unwrap();
    assert_eq!(action_count, 0);
    assert_eq!(
        f.service.delete_session("admin", &a_sid).unwrap_err().code(),
        "NOT_FOUND"
    );
}

#[tokio::test]
async fn chat_context_and_history_are_isolated_per_session() {
    let f = AssistantFixture::new();
    setup_model(&f).await;
    let a = say(&f, None, "alpha-secret-topic").await;
    let b = say(&f, None, "beta-first-topic").await;
    let _b2 = say(&f, Some(&b.session.id), "beta-follow-up").await;

    let ctx_texts = f.provider.last_context_texts();
    assert!(ctx_texts.iter().any(|t| t == "beta-first-topic"), "context: {ctx_texts:?}");
    assert!(ctx_texts.iter().any(|t| t == "beta-follow-up"));
    assert!(!ctx_texts.iter().any(|t| t.contains("alpha-secret-topic")), "context leaked: {ctx_texts:?}");

    assert_eq!(f.service.list_messages("admin", Some(&a.session.id)).unwrap().len(), 2);
    assert_eq!(f.service.list_messages("admin", Some(&b.session.id)).unwrap().len(), 4);
}

#[tokio::test]
async fn draft_chat_fails_without_model_without_creating_session() {
    let f = AssistantFixture::new();
    let err = f.service.chat(ChatRequest {
        workspace_id: "admin".into(),
        model_id: None,
        session_id: None,
        message: "hello".into(),
    }).await.unwrap_err();
    assert_eq!(err.code(), "NOT_FOUND");
    assert!(f.service.list_sessions("admin").unwrap().is_empty());
}

#[tokio::test]
async fn rpc_dispatch_handles_session_routes() {
    let f = AssistantFixture::new();
    setup_model(&f).await;
    let r = say(&f, None, "first rpc msg").await;
    let sid = r.session.id.clone();

    let listed = dispatch(&f.service, "assistant.sessions.list", serde_json::json!({"workspaceId": "admin"})).await.unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);

    let renamed = dispatch(&f.service, "assistant.sessions.rename", serde_json::json!({"workspaceId": "admin", "sessionId": sid, "title": "新名字"})).await.unwrap();
    assert_eq!(renamed["title"], "新名字");

    let no_sid_hist = dispatch(&f.service, "assistant.chat.history", serde_json::json!({"workspaceId": "admin"})).await.unwrap();
    assert_eq!(no_sid_hist.as_array().unwrap().len(), 0);
    let with_sid_hist = dispatch(&f.service, "assistant.chat.history", serde_json::json!({"workspaceId": "admin", "sessionId": sid})).await.unwrap();
    assert_eq!(with_sid_hist.as_array().unwrap().len(), 2);
    let actions = dispatch(&f.service, "assistant.chat.actions", serde_json::json!({"workspaceId": "admin"})).await.unwrap();
    assert_eq!(actions.as_array().unwrap().len(), 0);

    let deleted = dispatch(&f.service, "assistant.sessions.delete", serde_json::json!({"workspaceId": "admin", "sessionId": sid})).await.unwrap();
    assert_eq!(deleted["success"], true);
    assert!(f.service.list_sessions("admin").unwrap().is_empty());
}
