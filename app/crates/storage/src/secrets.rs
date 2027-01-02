use kempt_core::{branding::BUNDLE_ID, error::AppError, secrets::SecretStore};

pub struct KeyringSecretStore {
    service: String,
}

impl Default for KeyringSecretStore {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyringSecretStore {
    pub fn new() -> Self {
        Self {
            service: BUNDLE_ID.into(),
        }
    }

    fn entry(&self, reference: &str) -> Result<keyring::Entry, AppError> {
        keyring::Entry::new(&self.service, reference).map_err(map_keyring_error)
    }
}

impl SecretStore for KeyringSecretStore {
    fn get(&self, reference: &str) -> Result<String, AppError> {
        self.entry(reference)?
            .get_password()
            .map_err(map_keyring_error)
    }

    fn set(&self, reference: &str, value: &str) -> Result<(), AppError> {
        self.entry(reference)?
            .set_password(value)
            .map_err(map_keyring_error)
    }

    fn delete(&self, reference: &str) -> Result<(), AppError> {
        match self.entry(reference)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(map_keyring_error(error)),
        }
    }
}

fn map_keyring_error(error: keyring::Error) -> AppError {
    match error {
        keyring::Error::NoEntry => {
            AppError::SecretStore("Credential not found in system keychain".into())
        }
        other => AppError::SecretStore(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_keychain_item_maps_to_readable_error() {
        let err = map_keyring_error(keyring::Error::NoEntry);
        assert_eq!(err.code(), "SECRET_STORE");
        assert!(err.to_string().contains("keychain"));
        assert!(!err.to_string().contains("No matching entry"));
    }
}
