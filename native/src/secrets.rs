//! 密钥只写入系统凭据库（service `ameya.ai`）：Windows 凭据管理器、macOS 钥匙串
//! 或 Linux secret service。服务名是已有用户数据的一部分，不能改。

use std::collections::HashMap;
use std::sync::Mutex;

use ameya_core::ai::settings::SecretStore;

const SERVICE_NAME: &str = "ameya.ai";

fn store_label() -> &'static str {
    if cfg!(windows) {
        "Windows 凭据"
    } else {
        "系统凭据"
    }
}

/// System credential manager store (platform-native via `keyring`).
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemCredentialStore;

impl SystemCredentialStore {
    fn credential_entry(name: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE_NAME, name)
            .map_err(|error| format!("创建{}项失败：{error}", store_label()))
    }
}

impl SecretStore for SystemCredentialStore {
    fn read_secret(&self, name: &str) -> Result<Option<String>, String> {
        match Self::credential_entry(name)?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(format!("读取{}失败：{error}", store_label())),
        }
    }

    fn write_secret(&self, name: &str, secret: &str) -> Result<(), String> {
        Self::credential_entry(name)?
            .set_password(secret)
            .map_err(|error| format!("保存{}失败：{error}", store_label()))
    }

    fn delete_secret(&self, name: &str) -> Result<(), String> {
        match Self::credential_entry(name)?.delete_credential() {
            Ok(()) => Ok(()),
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(format!("删除{}失败：{error}", store_label())),
        }
    }
}

/// 测试用，不落盘。
#[derive(Debug, Default)]
pub struct InMemorySecretStore {
    secrets: Mutex<HashMap<String, String>>,
}

impl SecretStore for InMemorySecretStore {
    fn read_secret(&self, name: &str) -> Result<Option<String>, String> {
        let secrets = self
            .secrets
            .lock()
            .map_err(|_| "secret store lock is poisoned".to_string())?;
        Ok(secrets.get(name).cloned())
    }

    fn write_secret(&self, name: &str, secret: &str) -> Result<(), String> {
        let mut secrets = self
            .secrets
            .lock()
            .map_err(|_| "secret store lock is poisoned".to_string())?;
        secrets.insert(name.to_string(), secret.to_string());
        Ok(())
    }

    fn delete_secret(&self, name: &str) -> Result<(), String> {
        let mut secrets = self
            .secrets
            .lock()
            .map_err(|_| "secret store lock is poisoned".to_string())?;
        secrets.remove(name);
        Ok(())
    }
}
