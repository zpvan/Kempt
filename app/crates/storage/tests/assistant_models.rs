mod common;

use common::assistant::*;
use kempt_core::secrets::SecretStore;

#[tokio::test]
async fn model_listing_never_contains_api_key() {
    let fixture = AssistantFixture::new();
    fixture
        .service
        .save_model(sample_model(), Some("secret-value".into()), None)
        .await
        .unwrap();
    let json = serde_json::to_string(&fixture.service.list_models().unwrap()).unwrap();
    assert!(!json.contains("secret-value"));
    assert!(!json.contains("\"apiKey\":"));
    assert_eq!(
        fixture
            .secrets
            .get("assistant-model/invalid")
            .unwrap_err()
            .code(),
        "SECRET_STORE"
    );
}

#[tokio::test]
async fn default_model_switch_and_delete_are_consistent() {
    let fixture = AssistantFixture::new();
    let first = fixture
        .service
        .save_model(sample_model(), Some("first-secret".into()), None)
        .await
        .unwrap();
    let mut second_draft = sample_model();
    second_draft.name = "Second".into();
    let second = fixture
        .service
        .save_model(second_draft, Some("second-secret".into()), None)
        .await
        .unwrap();
    assert_eq!(second.len(), 2);
    assert_eq!(second.iter().filter(|model| model.is_default).count(), 1);
    let second_id = second
        .iter()
        .find(|model| model.name == "Second")
        .unwrap()
        .id
        .clone();
    fixture.service.set_default_model(&second_id).unwrap();
    assert!(fixture.service.list_models().unwrap()[0].is_default);
    fixture.service.delete_model(&second_id).unwrap();
    let remaining = fixture.service.list_models().unwrap();
    assert_eq!(remaining.len(), 1);
    assert!(remaining[0].is_default);
    assert_eq!(first.len(), 1);
}

#[test]
fn repository_persists_auth_method_roundtrip() {
    use kempt_core::assistant::{AssistantModel, AssistantModelRecord, AssistantRepository, AuthMethod, Provider};

    fn sample(id: &str, method: AuthMethod) -> AssistantModelRecord {
        AssistantModelRecord {
            model: AssistantModel {
                id: id.to_string(),
                provider: Provider::Kimi,
                name: "Kimi".to_string(),
                base_url: "https://api.kimi.com/coding/v1".to_string(),
                model: "k3".to_string(),
                is_default: true,
                created_at: "2027-01-02T00:00:00+00:00".to_string(),
                auth_method: method,
            },
            secret_ref: format!("secret-{id}"),
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let db = kempt_storage::Database::open(&dir.path().join("test.db")).unwrap();
    db.migrate().unwrap();
    let repo = kempt_storage::SqliteRepository::new(db);

    repo.save_model_record(&sample("m-oauth", AuthMethod::OAuth)).unwrap();
    repo.save_model_record(&sample("m-key", AuthMethod::ApiKey)).unwrap();

    assert_eq!(repo.get_model_record("m-oauth").unwrap().model.auth_method, AuthMethod::OAuth);
    assert_eq!(repo.get_model_record("m-key").unwrap().model.auth_method, AuthMethod::ApiKey);
    assert_eq!(repo.list_models().unwrap().len(), 2);
}
