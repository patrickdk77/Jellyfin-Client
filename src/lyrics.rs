use super::*;
use crate::{player::timestamp, ui::button};
use gpui_kit::component::button::Button;
use jfc_core::api::{Error, Lyrics};
use serde_json::{Value, json};

/// What the providers of the server have for a song.
pub(super) fn find_lyrics(client: &Client, id: &str) -> jfc_core::api::Result<Value> {
    client.request("GET", &format!("Audio/{id}/RemoteSearch/Lyrics"), &[], None)
}

/// The first words, for a list.
pub(super) fn preview(lines: &[Value]) -> String {
    let words = lines
        .iter()
        .filter_map(|line| line["Text"].as_str().filter(|text| !text.is_empty()));
    words.take(8).collect::<Vec<_>>().join(" / ")
}

/// Whether they follow the song.
pub(super) fn are_synced(lines: &[Value]) -> bool {
    lines.iter().any(|line| line["Start"].is_i64())
}

impl Desktop {
    /// The server loads lyrics of a provider and keeps them.
    pub(super) fn take_lyrics(&mut self, id: &str, found: &str, cx: &mut Context<Self>) {
        let path = format!("Audio/{id}/RemoteSearch/Lyrics/{found}");
        self.lyric_task(id, cx, move |client| {
            let saved = client.request("POST", &path, &[], None)?;
            Ok(serde_json::from_value(saved).unwrap_or_default())
        });
    }

    pub(super) fn delete_lyrics(&mut self, id: &str, cx: &mut Context<Self>) {
        let path = format!("Audio/{id}/Lyrics");
        self.lyric_task(id, cx, move |client| {
            client.request("DELETE", &path, &[], None)?;
            Ok(Lyrics::default())
        });
    }

    pub(super) fn upload_lyrics(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.pick_file(t!("Choose lyrics"), cx, move |app, file, cx| {
            let item_id = id.clone();
            app.lyric_task(&id, cx, move |client| {
                let format = file.extension().and_then(|e| e.to_str()).unwrap_or_default();
                let format = format.to_ascii_lowercase();
                if !["lrc", "elrc", "txt"].contains(&format.as_str()) {
                    return Err(Error::Refused(t!("Choose an LRC, ELRC or TXT file").into()));
                }
                let bytes = std::fs::read(&*file).map_err(|e| Error::Refused(e.to_string()))?;
                client.save_lyrics(&item_id, &format!("lyrics.{format}"), &bytes)
            });
        });
    }

    fn lyric_task(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
        run: impl FnOnce(&Client) -> jfc_core::api::Result<Lyrics> + Send + 'static,
    ) {
        self.content.admin_edits.remove("Delete");
        let id = id.to_owned();
        self.page_task("Lyrics", cx, move |client| {
            let before = json!(client.lyrics(&id)?);
            let saved = json!(run(client)?);
            let mut lyrics = json!(client.lyrics(&id)?);
            for _ in 0..10 {
                if lyrics != before {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
                lyrics = json!(client.lyrics(&id)?);
            }
            if lyrics == before && saved != before && saved != json!(Lyrics::default()) {
                lyrics["OldInUse"] = true.into();
            }
            Ok(lyrics)
        });
    }

    pub(super) fn find_lyrics(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.page_task("Found", cx, move |client| find_lyrics(client, &id));
    }

    pub(super) fn lyric_editor(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let data = &self.content.server_data;
        let mut view = self.item_page("lyric-editor", cx);
        if data.is_null() {
            return view
                .children(self.loading.then_some(t!("Loading...")))
                .into_any_element();
        }
        let lines = data["Lyrics"]["Lyrics"].as_array().map_or(&[][..], Vec::as_slice);
        let confirm = self.content.admin_edits.contains_key("Delete");
        let [find_id, upload_id, delete_id] = [id.to_owned(), id.to_owned(), id.to_owned()];
        view = view.child(
            div()
                .flex()
                .gap_3()
                .child(
                    button("find-lyrics", t!("Search")).on_click(cx.listener(move |app, _, _, cx| {
                        app.find_lyrics(&find_id, cx);
                    })),
                )
                .child(
                    button("upload-lyrics", t!("Upload")).on_click(cx.listener(move |app, _, _, cx| {
                        app.upload_lyrics(&upload_id, cx);
                    })),
                )
                .children((!lines.is_empty()).then(|| {
                    button(
                        "delete-lyrics",
                        if confirm { t!("Confirm delete") } else { t!("Delete") },
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if !confirm {
                            app.content.admin_edits.insert("Delete".into(), true.into());
                            cx.notify();
                            return;
                        }
                        app.delete_lyrics(&delete_id, cx);
                    }))
                })),
        );
        if let Some(found) = data["Found"].as_array() {
            let mut results = div().mt_3();
            for (n, result) in found.iter().enumerate() {
                let Some(lyric_id) = result["Id"].as_str() else {
                    continue;
                };
                let lines = result["Lyrics"]["Lyrics"].as_array().map_or(&[][..], Vec::as_slice);
                let synced = are_synced(lines);
                let provider = result["ProviderName"].as_str().unwrap_or(t!("Unknown"));
                let title = format!("{provider} · {}", if synced { t!("Synced") } else { t!("Not synced") });
                let preview = preview(lines);
                let (id, lyric_id) = (id.to_owned(), lyric_id.to_owned());
                results = results.child(
                    Self::file_row(title, preview).child(
                        Button::new(("download-lyrics", n))
                            .label(t!("Download"))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.take_lyrics(&id, &lyric_id, cx);
                            })),
                    ),
                );
            }
            view = view.child(if found.is_empty() {
                results.child(t!("No lyrics found"))
            } else {
                results
            });
        }
        view.children(self.loading.then(|| div().mt_3().child(t!("Loading..."))))
            .child(
                div()
                    .mt_5()
                    .children((data["Lyrics"]["OldInUse"] == true).then(|| {
                        div()
                            .mb_3()
                            .child(t!("The old lyrics are still in use. Delete them to use the new ones."))
                    }))
                    .children(lines.is_empty().then_some(t!("No lyrics")))
                    .children(lines.iter().map(|line| {
                        div()
                            .flex()
                            .gap_4()
                            .children(line["Start"].as_i64().map(|start| {
                                div()
                                    .w(px(64.))
                                    .flex_none()
                                    .opacity(faint(0.7))
                                    .child(timestamp(start as f64 / 1e7))
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(line["Text"].as_str().unwrap_or_default().to_owned()),
                            )
                    })),
            )
            .into_any_element()
    }
}
