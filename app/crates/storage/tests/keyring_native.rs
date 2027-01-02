#![cfg(target_os = "macos")]

use kempt_core::secrets::SecretStore;
use kempt_storage::KeyringSecretStore;
use std::process::Command;

const CHILD_ENV: &str = "KEMPT_KEYRING_CHILD_SPEC";

#[test]
fn keyring_child_read() {
    let Ok(spec) = std::env::var(CHILD_ENV) else {
        return;
    };
    let (account, expected) = spec.split_once('|').expect("invalid spec");
    let store = KeyringSecretStore::new();
    let value = store
        .get(account)
        .expect("child process failed to read secret from keychain");
    assert_eq!(value, expected, "child read wrong secret value");
}

#[test]
fn keyring_store_persists_across_instances_and_processes() {
    let store = KeyringSecretStore::new();
    let account = format!("kempt-keychain-test-{}", uuid::Uuid::new_v4());
    let secret_value = "oauth-json-test-value-1234567890";

    store.set(&account, secret_value).unwrap();

    let store2 = KeyringSecretStore::new();
    assert_eq!(
        store2.get(&account).unwrap(),
        secret_value,
        "second store instance failed to read what first instance wrote"
    );

    let exe = std::env::current_exe().unwrap();
    let output = Command::new(exe)
        .args(["--exact", "keyring_child_read", "--nocapture"])
        .env(CHILD_ENV, format!("{account}|{secret_value}"))
        .output()
        .expect("failed to spawn child test process");
    assert!(
        output.status.success(),
        "child process could not read keychain item:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    store.delete(&account).unwrap();
    assert!(store.get(&account).is_err());
}
