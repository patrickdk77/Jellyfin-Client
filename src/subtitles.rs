use super::*;
use crate::ui::button;
use base64::{Engine, engine::general_purpose::STANDARD};
use gpui_kit::component::{button::Button, checkbox::Checkbox};
use jfc_core::api::Error;
use serde_json::{Value, json};

const FORMATS: &[&str] = &["srt", "vtt", "ass", "ssa", "sub"];

/// What the providers of the server have in a language.
pub(super) fn find_subtitles(client: &Client, id: &str, language: &str) -> jfc_core::api::Result<Value> {
    let path = format!("Items/{id}/RemoteSearch/Subtitles/{language}");
    client.request("GET", &path, &[], None)
}

/// The languages that the server knows, with their codes.
pub(super) fn languages(cultures: &Value) -> impl Iterator<Item = (&str, &str)> {
    let cultures = cultures.as_array().into_iter().flatten();
    let languages = cultures.filter_map(|culture| {
        let code = culture["ThreeLetterISOLanguageName"].as_str()?;
        Some((code, culture["DisplayName"].as_str()?))
    });
    languages.filter(|(code, _)| !code.is_empty())
}

impl Desktop {
    /// The server loads subtitles of a provider and keeps them.
    pub(super) fn take_subtitles(&mut self, id: &str, found: &str, cx: &mut Context<Self>) {
        let path = format!("Items/{id}/RemoteSearch/Subtitles/{found}");
        self.subtitle_task(id, cx, move |client, _| {
            client.request("POST", &path, &[], None).map(drop)
        });
    }

    /// Deletes a file with subtitles from the server. Its number can be another one by now.
    pub(super) fn delete_subtitles(&mut self, id: &str, file: String, cx: &mut Context<Self>) {
        let item_id = id.to_owned();
        self.subtitle_task(id, cx, move |client, item| {
            let streams = item["MediaStreams"].as_array();
            let index = streams
                .into_iter()
                .flatten()
                .find(|stream| stream["Path"] == file.as_str())
                .and_then(|stream| stream["Index"].as_i64())
                .ok_or(Error::NotFound)?;
            let path = format!("Videos/{item_id}/Subtitles/{index}");
            client.request("DELETE", &path, &[], None).map(drop)
        });
    }

    fn subtitle_task(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
        run: impl FnOnce(&Client, &Value) -> jfc_core::api::Result<()> + Send + 'static,
    ) {
        let path = format!("Items/{id}");
        self.page_task("Item", cx, move |client| {
            let user = [("userId".to_owned(), "{userId}".to_owned())];
            let before = client.request("GET", &path, &user, None)?;
            run(client, &before)?;
            let mut item = client.request("GET", &path, &user, None)?;
            for _ in 0..10 {
                if item["MediaStreams"] != before["MediaStreams"] {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
                item = client.request("GET", &path, &user, None)?;
            }
            Ok(item)
        });
    }

    pub(super) fn subtitle_editor(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let data = &self.content.server_data;
        let edits = &self.content.admin_edits;
        let mut view = self.item_page("subtitle-editor", cx);
        if data.is_null() {
            return view
                .children(self.loading.then_some(t!("Loading...")))
                .into_any_element();
        }
        let mut empty = true;
        for stream in data["Item"]["MediaStreams"].as_array().into_iter().flatten() {
            if stream["Type"] != "Subtitle" {
                continue;
            }
            empty = false;
            let title = stream["DisplayTitle"].as_str().unwrap_or(t!("Unknown")).to_owned();
            let file = stream["Path"].as_str().filter(|_| stream["IsExternal"] == true);
            let mut line = Self::file_row(title, file.unwrap_or(t!("Embedded")).to_owned());
            if let Some(file) = file.filter(|_| self.policy.is_administrator) {
                let confirm = edits.get("Delete").and_then(Value::as_str) == Some(file);
                let (id, file) = (id.to_owned(), file.to_owned());
                line = line.child(
                    Button::new(SharedString::from(format!("delete-{file}")))
                        .label(if confirm { t!("Confirm delete") } else { t!("Delete") })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if !confirm {
                                app.content.admin_edits.insert("Delete".into(), file.as_str().into());
                                cx.notify();
                                return;
                            }
                            app.content.admin_edits.remove("Delete");
                            app.delete_subtitles(&id, file.clone(), cx);
                        })),
                );
            }
            view = view.child(line);
        }
        if empty {
            view = view.child(t!("No subtitles"));
        }

        let language = edits
            .get("Language")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let mut languages = languages(&data["Cultures"])
            .map(|(code, name)| (code.to_owned(), name.to_owned()))
            .collect::<Vec<_>>();
        if !languages.iter().any(|(code, _)| *code == language) {
            languages.insert(0, (language.clone(), language.clone()));
        }
        let [find_id, upload_id] = [id.to_owned(), id.to_owned()];
        let find_language = language.clone();
        view = view
            .child(div().mt_5().mb_2().text_lg().child(t!("Add subtitles")))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(Self::dropdown(
                        "subtitle-language".into(),
                        languages,
                        language.clone(),
                        |app, language: String| {
                            app.content.admin_edits.insert("Language".into(), language.into());
                            app.content.server_data["Found"] = Value::Null;
                        },
                        cx,
                    ))
                    .child(
                        button("find-subtitles", t!("Search")).on_click(cx.listener(move |app, _, _, cx| {
                            let (id, language) = (find_id.clone(), find_language.clone());
                            app.page_task("Found", cx, move |client| find_subtitles(client, &id, &language));
                        })),
                    )
                    .child(
                        button("upload-subtitle", t!("Upload")).on_click(cx.listener(move |app, _, _, cx| {
                            let (id, language) = (upload_id.clone(), language.clone());
                            app.pick_file(t!("Choose subtitles"), cx, move |app, file, cx| {
                                let edits = &app.content.admin_edits;
                                let [forced, impaired] =
                                    ["Forced", "HearingImpaired"].map(|key| edits.get(key) == Some(&Value::Bool(true)));
                                let path = format!("Videos/{id}/Subtitles");
                                app.subtitle_task(&id, cx, move |client, _| {
                                    let format = file.extension().and_then(|e| e.to_str()).unwrap_or_default();
                                    let format = format.to_ascii_lowercase();
                                    if !FORMATS.contains(&format.as_str()) {
                                        return Err(Error::Refused(
                                            t!("Choose an SRT, VTT, ASS, SSA or SUB file").into(),
                                        ));
                                    }
                                    let bytes = std::fs::read(file).map_err(|e| Error::Refused(e.to_string()))?;
                                    let body = json!({
                                        "Language": language,
                                        "Format": format,
                                        "IsForced": forced,
                                        "IsHearingImpaired": impaired,
                                        "Data": STANDARD.encode(bytes),
                                    });
                                    client.request("POST", &path, &[], Some(&body)).map(drop)
                                });
                            });
                        })),
                    )
                    .children(
                        [
                            ("Forced", texts!("Forced")),
                            ("HearingImpaired", texts!("Hearing impaired")),
                        ]
                        .map(|(key, label)| {
                            Checkbox::new(key)
                                .label(t(label))
                                .checked(edits.get(key) == Some(&Value::Bool(true)))
                                .on_click(cx.listener(move |app, on: &bool, _, cx| {
                                    app.content.admin_edits.insert(key.into(), (*on).into());
                                    cx.notify();
                                }))
                        }),
                    ),
            );
        if let Some(found) = data["Found"].as_array() {
            let mut results = div().mt_3();
            for (n, subtitle) in found.iter().enumerate() {
                let text = |key: &str| subtitle[key].as_str().filter(|t| !t.is_empty()).map(str::to_owned);
                let Some(subtitle_id) = text("Id") else { continue };
                let mut details = [text("ProviderName"), text("Format").map(|f| f.to_uppercase())]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>();
                if let Some(count) = subtitle["DownloadCount"].as_u64() {
                    details.push(plural!("%{count} download", "%{count} downloads", count = count));
                }
                for (key, label) in [
                    ("IsHashMatch", texts!("Exact match")),
                    ("Forced", texts!("Forced")),
                    ("HearingImpaired", texts!("Hearing impaired")),
                    ("AiTranslated", texts!("AI translated")),
                    ("MachineTranslated", texts!("Machine translated")),
                ] {
                    if subtitle[key] == true {
                        details.push(t(label).into());
                    }
                }
                let id = id.to_owned();
                results = results.child(
                    Self::file_row(
                        text("Name").unwrap_or_else(|| t!("Unknown").into()),
                        details.join(" · "),
                    )
                    .child(Button::new(("download-subtitle", n)).label(t!("Download")).on_click(
                        cx.listener(move |app, _, _, cx| {
                            app.take_subtitles(&id, &subtitle_id, cx);
                        }),
                    )),
                );
            }
            view = view.child(if found.is_empty() {
                results.child(t!("No subtitles found"))
            } else {
                results
            });
        }
        view.children(self.loading.then(|| div().mt_3().child(t!("Loading..."))))
            .into_any_element()
    }
}
