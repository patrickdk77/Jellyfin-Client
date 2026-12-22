use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, value::RawValue};

use crate::manifest::{Manifest, Setting};

pub const STORAGE_LIMIT: usize = 1024 * 1024;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Data {
    pub settings: Map<String, Value>,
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
    pub fn open(dir: &Path) -> Self {
        let path = dir.join("data.json");
        let data = fs::read(&path).ok().and_then(|bytes| {
            let data = serde_json::from_slice(&bytes).ok();
            if data.is_none() {
                let _ = fs::rename(&path, path.with_extension("json.bak"));
            }
            data
        });
        Self {
            path,
            data: Mutex::new(data.unwrap_or_default()),
            writing: Mutex::default(),
        }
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
            data.dirty = false;
            serde_json::to_vec_pretty(&*data).map_err(|e| e.to_string())?
        };
        let temporary = self.path.with_extension("json.tmp");
        fs::write(&temporary, bytes)
            .and_then(|()| fs::rename(&temporary, &self.path))
            .map_err(|e| {
                self.lock().dirty = true;
                format!("Cannot save {}: {e}", self.path.display())
            })
    }
}

impl Data {
    pub fn setting(&self, setting: &Setting) -> Value {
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
        self.settings.insert(key.into(), value.clone());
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
