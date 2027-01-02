use crate::{
    assistant::{AssistantModelDraft, AvailableModelsRequest},
    backup::{BackupRepository, FullBackup},
    chat::{ActionResult, ChatRepository, ChatRequest},
    diary::DiaryUpsertInput,
    oauth::{OAuthPollRequest, OAuthStartRequest},
    error::AppError,
    model::{Status, Task, WorkLog},
    repository::DiaryRepository,
    service::AppService,
};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::Value;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserId {
    user_id: String,
}

#[derive(Deserialize)]
struct Name {
    name: String,
}

#[derive(Deserialize)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TaskId {
    user_id: String,
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpsertTask {
    user_id: String,
    task: Task,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reorder {
    user_id: String,
    ordered_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MoveTask {
    user_id: String,
    id: String,
    status: Status,
    ordered_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetStatus {
    user_id: String,
    id: String,
    status: Status,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddLog {
    user_id: String,
    task_id: String,
    log: WorkLog,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateLog {
    user_id: String,
    log: WorkLog,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiaryUpsertRequest {
    user_id: String,
    entry: DiaryUpsertInput,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiaryDateRequest {
    user_id: String,
    date: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiaryImportRequest {
    user_id: String,
    entries: Vec<DiaryUpsertInput>,
}

#[derive(Deserialize)]
struct BackupRequest {
    backup: FullBackup,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveModelRequest {
    #[serde(flatten)]
    model: AssistantModelDraft,
    api_key: Option<String>,
    #[serde(default)]
    oauth_session_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceRequest {
    workspace_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChatSessionQuery {
    workspace_id: String,
    #[serde(default)]
    session_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenameSessionPayload {
    workspace_id: String,
    session_id: String,
    title: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeleteSessionPayload {
    workspace_id: String,
    session_id: String,
}


pub async fn dispatch<R>(
    service: &AppService<R>,
    method: &str,
    payload: Value,
) -> Result<Value, AppError>
where
    R: ChatRepository + BackupRepository + DiaryRepository,
{
    match method {
        "user.list" => output(service.list_users()?),
        "user.create" => output(service.create_user(&parse::<Name>(payload)?.name)?),
        "user.delete" => output(service.delete_user(&parse::<Id>(payload)?.id)?),
        "task.list" => {
            let input = parse::<UserId>(payload)?;
            output(service.list_tasks(&input.user_id)?)
        }
        "task.trash" => {
            let input = parse::<UserId>(payload)?;
            output(service.trash(&input.user_id)?)
        }
        "task.upsert" => {
            let input = parse::<UpsertTask>(payload)?;
            output(service.upsert_task(&input.user_id, input.task)?)
        }
        "task.delete" => {
            let input = parse::<TaskId>(payload)?;
            output(service.set_deleted(&input.user_id, &input.id, true)?)
        }
        "task.restore" => {
            let input = parse::<TaskId>(payload)?;
            output(service.set_deleted(&input.user_id, &input.id, false)?)
        }
        "task.purge" => {
            let input = parse::<TaskId>(payload)?;
            output(service.purge_task(&input.user_id, &input.id)?)
        }
        "task.reorder" => {
            let input = parse::<Reorder>(payload)?;
            output(service.reorder(&input.user_id, &input.ordered_ids)?)
        }
        "task.move" => {
            let input = parse::<MoveTask>(payload)?;
            output(service.move_task(
                &input.user_id,
                &input.id,
                input.status,
                &input.ordered_ids,
            )?)
        }
        "task.setStatus" => {
            let input = parse::<SetStatus>(payload)?;
            output(service.set_status(&input.user_id, &input.id, input.status)?)
        }
        "task.addLog" => {
            let input = parse::<AddLog>(payload)?;
            output(service.add_log(&input.user_id, &input.task_id, &input.log)?)
        }
        "task.updateLog" => {
            let input = parse::<UpdateLog>(payload)?;
            output(service.update_log(&input.user_id, &input.log)?)
        }
        "task.deleteLog" => {
            let input = parse::<TaskId>(payload)?;
            output(service.delete_log(&input.user_id, &input.id)?)
        }
        "diary.list" => {
            let input = parse::<UserId>(payload)?;
            output(service.list_diaries(&input.user_id)?)
        }
        "diary.upsert" => {
            let input = parse::<DiaryUpsertRequest>(payload)?;
            output(service.upsert_diary(&input.user_id, input.entry)?)
        }
        "diary.delete" => {
            let input = parse::<DiaryDateRequest>(payload)?;
            output(service.delete_diary(&input.user_id, &input.date)?)
        }
        "diary.import" => {
            let input = parse::<DiaryImportRequest>(payload)?;
            output(service.import_diaries(&input.user_id, input.entries)?)
        }
        "backup.export" => output(service.export_backup()?),
        "backup.restore" => output(service.import_backup(parse::<BackupRequest>(payload)?.backup)?),
        "legacy.importLocal" => {
            output(service.import_local(parse::<BackupRequest>(payload)?.backup)?)
        }
        "assistant.models.list" => output(service.list_models()?),
        "assistant.models.save" => {
            let input = parse::<SaveModelRequest>(payload)?;
            output(
                service
                    .save_model(input.model, input.api_key, input.oauth_session_id)
                    .await?,
            )
        }
        "assistant.oauth.start" => output(
            service
                .start_oauth(parse::<OAuthStartRequest>(payload)?)
                .await?,
        ),
        "assistant.oauth.poll" => output(
            service
                .poll_oauth(&parse::<OAuthPollRequest>(payload)?.session_id)
                .await?,
        ),

        "assistant.models.delete" => output(service.delete_model(&parse::<Id>(payload)?.id)?),
        "assistant.models.setDefault" => {
            output(service.set_default_model(&parse::<Id>(payload)?.id)?)
        }
        "assistant.models.available" => output(
            service
                .available_models(parse::<AvailableModelsRequest>(payload)?)
                .await?,
        ),
        "assistant.sessions.list" => {
            let input = parse::<WorkspaceRequest>(payload)?;
            output(service.list_sessions(&input.workspace_id)?)
        }
        "assistant.sessions.rename" => {
            let input = parse::<RenameSessionPayload>(payload)?;
            output(service.rename_session(
                &input.workspace_id,
                &input.session_id,
                &input.title,
            )?)
        }
        "assistant.sessions.delete" => {
            let input = parse::<DeleteSessionPayload>(payload)?;
            output(service.delete_session(&input.workspace_id, &input.session_id)?)
        }
        "assistant.chat.history" => {
            let input = parse::<ChatSessionQuery>(payload)?;
            output(service.list_messages(&input.workspace_id, input.session_id.as_deref())?)
        }
        "assistant.chat.actions" => {
            let input = parse::<ChatSessionQuery>(payload)?;
            output(service.list_actions(&input.workspace_id, input.session_id.as_deref())?)
        }
        "assistant.chat.chat" => output(service.chat(parse::<ChatRequest>(payload)?).await?),
        "assistant.chat.executeAction" => {
            let tasks = service.execute_action(&parse::<Id>(payload)?.id)?;
            output(ActionResult {
                success: true,
                tasks,
            })
        }
        "assistant.chat.rejectAction" => output(service.reject_action(&parse::<Id>(payload)?.id)?),
        _ => Err(AppError::NotFound(format!("Unknown RPC method: {method}"))),
    }
}

fn parse<T: DeserializeOwned>(payload: Value) -> Result<T, AppError> {
    serde_json::from_value(payload).map_err(|e| AppError::Validation(e.to_string()))
}

fn output<T: serde::Serialize>(value: T) -> Result<Value, AppError> {
    serde_json::to_value(value).map_err(|e| AppError::Storage(e.to_string()))
}
