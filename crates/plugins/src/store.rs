use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, value::RawValue};

use crate::manifest::{Manifest, Setting, SettingKind};
use jfc_secret::Secret;
use jfc_text::t;

pub const STORAGE_LIMIT: usize = 1024 * 1024;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Data {
    pub settings: Map<String, Value>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    secrets: BTreeMap<String, Secret>,
    pub storage: BTreeMap<String, Box<RawValue>>,
    #[serde(skip)]
    dirty: bool,
}

pub struct Store {
    path: PathBuf,
    data: Mutex<Data>,
    writing: Mutex<()>,
}

impl Store {
    pub fn open(dir: &Path, manifest: &Manifest) -> Self {
        let path = dir.join("data.json");
        let data = fs::read(&path).ok().and_then(|bytes| {
            let data = serde_json::from_slice(&bytes).ok();
            if data.is_none() {
                let _ = fs::rename(&path, path.with_extension("json.bak"));
            }
            data
        });
        let mut data: Data = data.unwrap_or_default();
        for setting in &manifest.settings {
            if matches!(setting.kind, SettingKind::Secret)
                && let Some(Value::String(value)) = data.settings.remove(&setting.key)
            {
                data.secrets.insert(setting.key.clone(), Secret(value));
                data.dirty = true;
            }
        }
        let store = Self {
            path,
            data: Mutex::new(data),
            writing: Mutex::default(),
        };
        let _ = store.save();
        store
    }

    pub fn lock(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn save(&self) -> Result<(), String> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes = {
            let mut data = self.lock();
            if !data.dirty {
                return Ok(());
            }
            let bytes = serde_json::to_vec_pretty(&*data).map_err(|e| e.to_string())?;
            data.dirty = false;
            bytes
        };
        let temporary = self.path.with_extension("json.tmp");
        fs::write(&temporary, bytes)
            .and_then(|()| fs::rename(&temporary, &self.path))
            .map_err(|e| {
                self.lock().dirty = true;
                t!("Cannot save %{path}: %{error}", path = self.path.display(), error = e)
            })
    }
}

impl Data {
    pub fn setting(&self, setting: &Setting) -> Value {
        if matches!(setting.kind, SettingKind::Secret)
            && let Some(secret) = self.secrets.get(&setting.key)
        {
            return Value::String(secret.0.clone());
        }
        let saved = self
            .settings
            .get(&setting.key)
            .filter(|value| setting.check(value).is_ok());
        saved.unwrap_or(&setting.default).clone()
    }

    pub fn all_settings(&self, manifest: &Manifest) -> Map<String, Value> {
        manifest
            .settings
            .iter()
            .map(|setting| (setting.key.clone(), self.setting(setting)))
            .collect()
    }

    pub fn set_setting(&mut self, manifest: &Manifest, key: &str, value: &Value) -> Result<bool, String> {
        let Some(setting) = manifest.settings.iter().find(|setting| setting.key == key) else {
            return Err(format!("manifest.json does not define a setting named \"{key}\""));
        };
        setting.check(value)?;
        if self.setting(setting) == *value {
            return Ok(false);
        }
        if matches!(setting.kind, SettingKind::Secret) {
            self.settings.remove(key);
            self.secrets
                .insert(key.into(), Secret(value.as_str().unwrap().to_owned()));
        } else {
            self.secrets.remove(key);
            self.settings.insert(key.into(), value.clone());
        }
        self.dirty = true;
        Ok(true)
    }

    pub fn set_storage(&mut self, key: &str, value: Option<&Value>) -> Result<(), String> {
        let Some(value) = value else {
            self.dirty |= self.storage.remove(key).is_some();
            return Ok(());
        };
        let raw = serde_json::value::to_raw_value(value).map_err(|e| e.to_string())?;
        let others: usize = self
            .storage
            .iter()
            .filter(|(name, _)| *name != key)
            .map(|(name, raw)| name.len() + raw.get().len())
            .sum();
        if others + key.len() + raw.get().len() > STORAGE_LIMIT {
            return Err("Plugin storage is limited to 1 MiB. Delete old keys first.".into());
        }
        self.storage.insert(key.into(), raw);
        self.dirty = true;
        Ok(())
    }
}
