use std::{collections::HashSet, fs, path::Path};

use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::net::NetRule;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub enum Permission {
    Library,
    LibraryWrite,
    Player,
    Ui,
    Styles,
    Notifications,
    Discord,
    Net(NetRule),
}

impl TryFrom<String> for Permission {
    type Error = String;

    fn try_from(name: String) -> Result<Self, String> {
        Ok(match name.as_str() {
            "library" => Self::Library,
            "library:write" => Self::LibraryWrite,
            "player" => Self::Player,
            "ui" => Self::Ui,
            "styles" => Self::Styles,
            "notifications" => Self::Notifications,
            "discord" => Self::Discord,
            other => match other.strip_prefix("net:") {
                Some(host) => Self::Net(NetRule::parse(host)?),
                None => return Err(format!("\"{other}\" is not a known permission")),
            },
        })
    }
}

impl From<Permission> for String {
    fn from(permission: Permission) -> Self {
        match permission {
            Permission::Library => "library".into(),
            Permission::LibraryWrite => "library:write".into(),
            Permission::Player => "player".into(),
            Permission::Ui => "ui".into(),
            Permission::Styles => "styles".into(),
            Permission::Notifications => "notifications".into(),
            Permission::Discord => "discord".into(),
            Permission::Net(rule) => {
                let scheme = if rule.http { "http://" } else { "" };
                let wildcard = if rule.subdomains { "*." } else { "" };
                let port = rule.port.map(|port| format!(":{port}")).unwrap_or_default();
                format!("net:{scheme}{wildcard}{}{port}", rule.host)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingKind {
    Boolean,
    Number,
    Text,
    Secret,
    Select,
    List,
    Color,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Setting {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: SettingKind,
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub default: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Choice>,
}

impl Setting {
    pub fn check(&self, value: &Value) -> Result<(), String> {
        let expected = match self.kind {
            SettingKind::Boolean if value.is_boolean() => return Ok(()),
            SettingKind::Boolean => "true or false".into(),
            SettingKind::Number => {
                let (min, max) = (self.min.unwrap_or(f64::MIN), self.max.unwrap_or(f64::MAX));
                if value.as_f64().is_some_and(|number| (min..=max).contains(&number)) {
                    return Ok(());
                }
                match (self.min, self.max) {
                    (Some(min), Some(max)) => format!("a number from {min} to {max}"),
                    (Some(min), None) => format!("a number of at least {min}"),
                    (None, Some(max)) => format!("a number of at most {max}"),
                    (None, None) => "a number".into(),
                }
            }
            SettingKind::Text | SettingKind::Secret if value.is_string() => return Ok(()),
            SettingKind::Text | SettingKind::Secret => "text".into(),
            SettingKind::Select => {
                if self.options.iter().any(|option| value.as_str() == Some(&option.value)) {
                    return Ok(());
                }
                let values: Vec<_> = self.options.iter().map(|option| option.value.as_str()).collect();
                format!("one of {}", values.join(", "))
            }
            SettingKind::List if value.as_array().is_some_and(|list| list.iter().all(Value::is_string)) => {
                return Ok(());
            }
            SettingKind::List => "a list of texts".into(),
            SettingKind::Color => {
                let hex = value
                    .as_str()
                    .and_then(|text| text.strip_prefix('#'))
                    .unwrap_or_default();
                if matches!(hex.len(), 3 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Ok(());
                }
                "a color like #00a4dc".into()
            }
        };
        Err(format!("Setting \"{}\" must be {expected}", self.key))
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: Version,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_main")]
    pub main: String,
    #[serde(default)]
    pub permissions: Vec<Permission>,
    #[serde(default)]
    pub settings: Vec<Setting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_app_version: Option<Version>,
}

fn default_main() -> String {
    "index.ts".into()
}

pub(crate) fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

impl Manifest {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let text =
            fs::read_to_string(dir.join("manifest.json")).map_err(|e| format!("Cannot read manifest.json: {e}"))?;
        let mut manifest: Self = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("manifest.json is not valid: {e}"))?;
        let folder = dir.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        if !valid_id(&manifest.id) {
            return Err("The id may only use a-z, 0-9 and -, up to 64 characters".into());
        }
        if manifest.id != folder {
            return Err(format!(
                "The id \"{}\" must equal the folder name \"{folder}\"",
                manifest.id
            ));
        }
        if manifest.name.trim().is_empty() {
            return Err("The name is empty".into());
        }
        for link in [&manifest.homepage, &manifest.source].into_iter().flatten() {
            if !Url::parse(link).is_ok_and(|url| matches!(url.scheme(), "http" | "https")) {
                return Err(format!("\"{link}\" is not a web address"));
            }
        }
        let mut keys = HashSet::new();
        for setting in &mut manifest.settings {
            if setting.key.is_empty() || !keys.insert(setting.key.clone()) {
                return Err(format!("Setting key \"{}\" is empty or used twice", setting.key));
            }
            if setting.kind == SettingKind::Select && setting.options.is_empty() {
                return Err(format!("Setting \"{}\" needs options", setting.key));
            }
            if setting.default.is_null() {
                setting.default = match setting.kind {
                    SettingKind::Boolean => json!(false),
                    SettingKind::Number => json!(setting.min.unwrap_or(0.0).min(setting.max.unwrap_or(f64::MAX))),
                    SettingKind::Text | SettingKind::Secret => json!(""),
                    SettingKind::Select => json!(setting.options[0].value),
                    SettingKind::List => json!([]),
                    SettingKind::Color => json!("#ffffff"),
                };
            }
            setting
                .check(&setting.default)
                .map_err(|e| format!("Default value: {e}"))?;
        }
        Ok(manifest)
    }

    pub fn net_rules(&self) -> Vec<NetRule> {
        self.permissions
            .iter()
            .filter_map(|permission| match permission {
                Permission::Net(rule) => Some(rule.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn allows_url(&self, url: &str) -> bool {
        Url::parse(url).is_ok_and(|url| {
            self.permissions
                .iter()
                .any(|permission| matches!(permission, Permission::Net(rule) if rule.allows(&url)))
        })
    }
}
