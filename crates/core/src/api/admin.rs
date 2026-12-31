use super::*;
use serde_json::json;
use ureq::http::Method;

#[derive(Clone, Debug, PartialEq)]
pub enum AdminEditor {
    NewUser,
    NewLibrary,
    RenameLibrary(String),
    Plugin(String),
    Backup(String),
    Tuner(String),
    Provider(String),
    Library(String),
    Task(String),
    Device(String),
    Log(String),
}

/// The folders of a library that the other options do not have.
fn folders_without<'a>(options: &'a Value, others: &Value) -> Vec<&'a Value> {
    let folders = |options: &'a Value| options["PathInfos"].as_array().into_iter().flatten();
    let has = |folder: &Value| {
        let others = others["PathInfos"].as_array().into_iter().flatten();
        others.into_iter().any(|other| other["Path"] == folder["Path"])
    };
    folders(options).filter(|folder| !has(folder)).collect()
}

impl AdminEditor {
    /// The folders that a library does not have any more with these options.
    pub fn folders_gone(&self, original: &Value, edited: &Value) -> Vec<String> {
        if !matches!(self, Self::Library(_)) {
            return Vec::new();
        }
        let paths = folders_without(original, edited).into_iter();
        paths
            .filter_map(|folder| Some(folder["Path"].as_str()?.to_owned()))
            .collect()
    }
}

impl Client {
    pub fn editor_data(&self, editor: &AdminEditor) -> Result<Value> {
        use AdminEditor::*;
        if !self.me()?.policy.is_administrator {
            return Err(Error::Unauthorized);
        }
        match editor {
            NewUser => Ok(json!({"Name":"","Password":""})),
            NewLibrary => Ok(json!({"Name":"","Type":"movies","Path":""})),
            RenameLibrary(name) => Ok(json!({"Name":name})),
            Plugin(id) | Task(id) if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') => {
                Err(Error::NotFound)
            }
            Plugin(id) => self.get(&format!("Plugins/{id}/Configuration"), &[]),
            Task(id) => {
                let task: Value = self.get(&format!("ScheduledTasks/{id}"), &[])?;
                Ok(json!({"Triggers":task["Triggers"]}))
            }
            Backup(path) => {
                let list: Vec<Value> = self.get("Backup", &[])?;
                if !list.iter().any(|v| v["Path"] == *path) || path.is_empty() {
                    return Err(Error::NotFound);
                }
                self.get("Backup/Manifest", &[("path", path)])
            }
            Device(id) => {
                let options: Value = self.get("Devices/Options", &[("id", id)])?;
                Ok(json!({"CustomName":options["CustomName"]}))
            }
            Log(name) => self
                .call(Method::GET, "System/Logs/Log", &[("name", name)], None)
                .map(Value::String),
            Library(id) => {
                let list: Vec<Value> = self.get("Library/VirtualFolders", &[])?;
                list.into_iter()
                    .find(|r| r["ItemId"] == *id)
                    .and_then(|mut r| r.get_mut("LibraryOptions").map(Value::take))
                    .ok_or(Error::NotFound)
            }
            Tuner(id) | Provider(id) => {
                let tuner = matches!(editor, Tuner(_));
                let mut data = if id.is_empty() {
                    if tuner {
                        json!({"Type":"m3u","TunerCount":0,"FallbackMaxStreamingBitrate":30000000,"ImportFavoritesOnly":false,"AllowStreamSharing":true,"EnableStreamLooping":false,"AllowHWTranscoding":false,"AllowFmp4TranscodingContainer":false,"IgnoreDts":false,"ReadAtNativeFramerate":false})
                    } else {
                        let mut settings: Value = self.get("LiveTv/ListingProviders/Default", &[])?;
                        settings["Type"] = json!("xmltv");
                        settings["EnableAllTuners"] = json!(true);
                        settings
                    }
                } else {
                    let settings: Value = self.get("System/Configuration/livetv", &[])?;
                    settings[if tuner { "TunerHosts" } else { "ListingProviders" }]
                        .as_array()
                        .and_then(|rows| rows.iter().find(|r| r["Id"] == *id))
                        .cloned()
                        .ok_or(Error::NotFound)?
                };
                let fields: &[&str] = if tuner {
                    &["FriendlyName", "Url", "UserAgent", "DeviceId"]
                } else {
                    &["Path", "Username", "ZipCode", "Lineup", "Country", "Password"]
                };
                for key in fields {
                    if data[*key].is_null() {
                        data[*key] = json!("");
                    }
                }
                Ok(data)
            }
        }
    }

    pub fn apply_editor(&self, editor: &AdminEditor, original: &Value, edited: &Value, remove: bool) -> Result<()> {
        use AdminEditor::*;
        if !original.is_object() || !edited.is_object() || self.editor_data(editor)? != *original {
            return Err(Error::Refused(t!("Server data changed. Refresh before saving.").into()));
        }
        if remove && !matches!(editor, Tuner(_) | Provider(_)) {
            return Err(Error::Unauthorized);
        }
        match editor {
            NewUser | NewLibrary | RenameLibrary(_) => {
                let name = edited["Name"].as_str().unwrap_or_default().trim();
                if name.is_empty() {
                    return Err(Error::Refused(t!("Enter a name").into()));
                }
                if let RenameLibrary(old) = editor {
                    self.call(
                        Method::POST,
                        "Library/VirtualFolders/Name",
                        &[("name", old), ("newName", name)],
                        None,
                    )
                } else if matches!(editor, NewUser) {
                    self.call(
                        Method::POST,
                        "Users/New",
                        &[],
                        Some(&json!({"Name":name,"Password":edited["Password"]})),
                    )
                } else {
                    let path = edited["Path"].as_str().unwrap_or_default().trim();
                    if path.is_empty() {
                        return Err(Error::Refused(t!("Enter the folder path on the server").into()));
                    }
                    let mut query = vec![("name", name), ("refreshLibrary", "true")];
                    if let Some(kind) = edited["Type"].as_str().filter(|s| !s.is_empty()) {
                        query.push(("collectionType", kind));
                    }
                    self.call(
                        Method::POST,
                        "Library/VirtualFolders",
                        &query,
                        Some(&json!({"LibraryOptions":{"PathInfos":[{"Path":path}]}})),
                    )
                }
            }
            Plugin(id) => self.call(Method::POST, &format!("Plugins/{id}/Configuration"), &[], Some(edited)),
            Task(id) if edited["Triggers"].is_array() => self.call(
                Method::POST,
                &format!("ScheduledTasks/{id}/Triggers"),
                &[],
                Some(&edited["Triggers"]),
            ),
            Backup(path) => self.call(
                Method::POST,
                "Backup/Restore",
                &[],
                Some(&json!({"ArchiveFileName":path})),
            ),
            Device(id) => self.call(Method::POST, "Devices/Options", &[("id", id)], Some(edited)),
            Library(id) => {
                // With the options the server takes a folder that is not there.
                for folder in folders_without(edited, original) {
                    let path = folder["Path"].as_str().unwrap_or_default();
                    let folder = json!({"Path":path,"IsFile":false});
                    let answer = self.call(Method::POST, "Environment/ValidatePath", &[], Some(&folder));
                    answer.map_err(|error| match error {
                        Error::NotFound => Error::Refused(t!("The server has no folder %{path}", path = path)),
                        error => error,
                    })?;
                }
                // The options add folders, but they take none out. One that goes stays in them until it is out.
                let gone = folders_without(original, edited);
                let mut options = edited.clone();
                let mut name = String::new();
                if !gone.is_empty() {
                    let list: Vec<Value> = self.get("Library/VirtualFolders", &[])?;
                    let library = list.iter().find(|library| library["ItemId"] == *id);
                    let library = library.ok_or(Error::NotFound)?;
                    name = library["Name"].as_str().unwrap_or_default().to_owned();
                    if let Some(folders) = options["PathInfos"].as_array_mut() {
                        folders.extend(gone.iter().map(|folder| (*folder).clone()));
                    }
                }
                let mut answer = self.call(
                    Method::POST,
                    "Library/VirtualFolders/LibraryOptions",
                    &[],
                    Some(&json!({"Id":id,"LibraryOptions":options})),
                )?;
                for path in gone.iter().filter_map(|folder| folder["Path"].as_str()) {
                    let query = [("name", name.as_str()), ("path", path)];
                    answer = self.call(Method::DELETE, "Library/VirtualFolders/Paths", &query, None)?;
                }
                Ok(answer)
            }
            Tuner(id) | Provider(id) => {
                let tuner = matches!(editor, Tuner(_));
                let path = if tuner {
                    "LiveTv/TunerHosts"
                } else {
                    "LiveTv/ListingProviders"
                };
                if remove {
                    if id.is_empty() {
                        return Err(Error::NotFound);
                    }
                    return self.call(Method::DELETE, path, &[("id", id)], None).map(drop);
                }
                let mut body = edited.clone();
                if body["Type"].as_str().is_none_or(|s| s.trim().is_empty()) || body["Id"] != original["Id"] {
                    return Err(Error::Refused(t!("Invalid source").into()));
                }
                if !tuner && body["Password"] != original["Password"] {
                    use sha1::{Digest, Sha1};
                    let pass = body["Password"].as_str().unwrap_or_default();
                    if !pass.is_empty() {
                        body["Password"] = json!(format!("{:x}", Sha1::digest(pass.as_bytes())));
                    }
                }
                if tuner && body["Url"] == "" || !tuner && body["Type"] == "xmltv" && body["Path"] == "" {
                    return Err(Error::Refused(t!("Enter a source URL or file path").into()));
                }
                for key in [
                    "FriendlyName",
                    "UserAgent",
                    "DeviceId",
                    "Password",
                    "Username",
                    "ZipCode",
                    "Lineup",
                    "Country",
                ] {
                    if body[key] == "" {
                        body[key] = Value::Null;
                    }
                }
                self.call(Method::POST, path, &[], Some(&body))
            }
            _ => return Err(Error::Refused(t!("Invalid settings").into())),
        }
        .map(drop)
    }
}
