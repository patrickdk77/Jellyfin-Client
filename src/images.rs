use super::*;
use crate::ui::button;
use gpui_kit::{
    assets::IconName,
    component::{button::Button, checkbox::Checkbox},
};
use jfc_core::api::{Error, ImageKind, ImageOptions};
use serde_json::Value;
use std::sync::atomic::Ordering;

const KINDS: &[(ImageKind, &str)] = &[
    (ImageKind::Primary, "Primary"),
    (ImageKind::Backdrop, "Backdrop"),
    (ImageKind::Logo, "Logo"),
    (ImageKind::Thumb, "Thumb"),
    (ImageKind::Banner, "Banner"),
    (ImageKind::Art, "Art"),
    (ImageKind::Disc, "Disc"),
    (ImageKind::Box, "Box"),
    (ImageKind::BoxRear, "Box rear"),
    (ImageKind::Menu, "Menu"),
];
const REMOTE_LIMIT: u64 = 24;

impl Desktop {
    fn image_task(
        &mut self,
        id: &str,
        list: &'static str,
        query: Vec<(String, String)>,
        cx: &mut Context<Self>,
        run: impl FnOnce(&Client) -> jfc_core::api::Result<()> + Send + 'static,
    ) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.notice.clear();
        let path = format!("Items/{id}/{list}");
        let generation = self.generation.load(Ordering::Relaxed);
        self.run_task(
            cx,
            move |client| Ok(run(&client).and_then(|()| client.request("GET", &path, &query, None))),
            move |app, result, _| {
                let current = app.generation.load(Ordering::Relaxed) == generation;
                if current {
                    app.loading = false;
                }
                match result {
                    Ok(value) if current => app.content.server_data[list] = value,
                    Ok(_) => {}
                    Err(e) => app.notice = e.to_string(),
                }
            },
        );
    }

    fn find_images(&mut self, id: &str, start: u64, cx: &mut Context<Self>) {
        let edits = &self.content.admin_edits;
        let text = |key: &str, unset: &str| edits.get(key).and_then(Value::as_str).unwrap_or(unset).to_owned();
        let all = edits.get("AllLanguages") == Some(&Value::Bool(true));
        let mut query = vec![
            ("type".into(), text("Type", "Primary")),
            ("startIndex".into(), start.to_string()),
            ("limit".into(), REMOTE_LIMIT.to_string()),
            ("includeAllLanguages".into(), all.to_string()),
        ];
        let provider = text("Provider", "");
        if !provider.is_empty() {
            query.push(("providerName".into(), provider));
        }
        self.content.admin_edits.insert("Start".into(), start.into());
        self.image_task(id, "RemoteImages", query, cx, |_| Ok(()));
    }

    pub(super) fn image_editor(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let data = &self.content.server_data;
        let edits = &self.content.admin_edits;
        let mut view = div()
            .id(("image-editor", self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .child(
                div()
                    .flex()
                    .gap_4()
                    .items_center()
                    .mb_4()
                    .child(button("back", "Back").on_click(cx.listener(|app, _, _, cx| app.back(cx))))
                    .child(
                        div()
                            .text_xl()
                            .flex_1()
                            .truncate()
                            .child(data["Item"]["Name"].as_str().unwrap_or_default().to_owned()),
                    ),
            );
        if data.is_null() {
            return view.children(self.loading.then_some("Loading...")).into_any_element();
        }
        let card = |url: Option<String>, title: String, image: &Value| {
            let size = match (image["Width"].as_u64(), image["Height"].as_u64()) {
                (Some(width), Some(height)) if width > 0 && height > 0 => format!("{width} x {height}"),
                _ => "Unknown size".into(),
            };
            let missing = url
                .as_ref()
                .is_some_and(|url| matches!(self.images.get(url), Some(None)));
            div()
                .w(rems(15.))
                .p_2()
                .flex()
                .flex_col()
                .gap_1()
                .rounded_md()
                .bg(rgb(0x202020))
                .child(
                    div()
                        .h(rems(9.2))
                        .flex()
                        .items_center()
                        .justify_center()
                        .children(missing.then_some("No preview"))
                        .children(url.and_then(|url| self.artwork(url)).map(|image| {
                            img(image)
                                .size_full()
                                .max_h_full()
                                .rounded_md()
                                .object_fit(ObjectFit::Contain)
                        })),
                )
                .child(div().text_sm().truncate().child(title))
                .child(div().text_xs().opacity(0.7).child(size))
        };
        let images = data["Images"].as_array().map(Vec::as_slice).unwrap_or_default();
        let backdrops = images.iter().filter(|image| image["ImageType"] == "Backdrop").count() as u64;
        let mut current = div().flex().flex_wrap().gap_3();
        for &(kind, name) in KINDS {
            let kind_name = format!("{kind:?}");
            for image in images.iter().filter(|image| image["ImageType"] == kind_name.as_str()) {
                let index = image["ImageIndex"].as_u64();
                let format = if matches!(kind, ImageKind::Logo | ImageKind::Art | ImageKind::Disc) {
                    "Png"
                } else {
                    "Jpg"
                };
                let options = ImageOptions {
                    tag: image["ImageTag"].as_str().map(str::to_owned),
                    index: index.map(|index| index as u32),
                    max_width: Some(480),
                    format: Some(format.into()),
                    ..Default::default()
                };
                let url = self
                    .client
                    .as_ref()
                    .and_then(|client| client.image_url(id, kind, &options).ok());
                let title = match index {
                    Some(index) if backdrops > 1 => format!("{name} {}", index + 1),
                    _ => name.to_owned(),
                };
                let target = match index {
                    Some(index) => format!("{kind_name}/{index}"),
                    None => kind_name.clone(),
                };
                let confirm = edits.get("Delete").and_then(Value::as_str) == Some(&target);
                let mut actions = div().mt_1().flex().gap_2();
                if let Some(index) = index.filter(|_| kind == ImageKind::Backdrop) {
                    for (label, icon, to) in [
                        ("Move left", IconName::ChevronLeft, index.checked_sub(1)),
                        (
                            "Move right",
                            IconName::ChevronRight,
                            Some(index + 1).filter(|to| *to < backdrops),
                        ),
                    ] {
                        let Some(to) = to else { continue };
                        let id = id.to_owned();
                        actions = actions.child(
                            Button::new(SharedString::from(format!("{label}-{index}")))
                                .icon(icon)
                                .tooltip(label)
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    let path = format!("Items/{id}/Images/Backdrop/{index}/Index");
                                    app.content.admin_edits.remove("Delete");
                                    app.image_task(&id, "Images", Vec::new(), cx, move |client| {
                                        let query = [("newIndex".to_owned(), to.to_string())];
                                        client.request("POST", &path, &query, None).map(drop)
                                    });
                                })),
                        );
                    }
                }
                let id = id.to_owned();
                actions = actions.child(
                    Button::new(SharedString::from(format!("delete-{target}")))
                        .label(if confirm { "Confirm delete" } else { "Delete" })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if !confirm {
                                app.content.admin_edits.insert("Delete".into(), target.as_str().into());
                                cx.notify();
                                return;
                            }
                            app.content.admin_edits.remove("Delete");
                            let path = format!("Items/{id}/Images/{target}");
                            app.image_task(&id, "Images", Vec::new(), cx, move |client| {
                                client.request("DELETE", &path, &[], None).map(drop)
                            });
                        })),
                );
                current = current.child(card(url, title, image).child(actions));
            }
        }
        view = view.child(if images.is_empty() {
            div().child("No images")
        } else {
            current
        });

        let kind = edits
            .get("Type")
            .and_then(Value::as_str)
            .unwrap_or("Primary")
            .to_owned();
        let mut providers = vec![(String::new(), "All providers".to_owned())];
        for provider in data["Providers"].as_array().into_iter().flatten() {
            let supported = provider["SupportedImages"].as_array();
            if let Some(name) = provider["Name"].as_str()
                && supported.is_some_and(|kinds| kinds.iter().any(|k| *k == kind.as_str()))
            {
                providers.push((name.to_owned(), name.to_owned()));
            }
        }
        let [find_id, upload_id] = [id.to_owned(), id.to_owned()];
        view = view.child(div().mt_5().mb_2().text_lg().child("Add image")).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(Self::dropdown(
                    "image-type".into(),
                    KINDS
                        .iter()
                        .map(|(kind, name)| (format!("{kind:?}"), (*name).to_owned()))
                        .collect(),
                    kind.clone(),
                    |app, kind: String| {
                        app.content.admin_edits.insert("Type".into(), kind.into());
                        app.content.admin_edits.remove("Provider");
                        app.content.server_data["RemoteImages"] = Value::Null;
                    },
                    cx,
                ))
                .child(
                    button("upload-image", "Upload").on_click(cx.listener(move |app, _, _, cx| {
                        let picker = cx.prompt_for_paths(PathPromptOptions {
                            files: true,
                            directories: false,
                            multiple: false,
                            prompt: Some("Choose image".into()),
                        });
                        let (id, kind) = (upload_id.clone(), kind.clone());
                        let generation = app.generation.load(Ordering::Relaxed);
                        cx.spawn(async move |this, cx| {
                            let selection = picker.await;
                            let _ = this.update(cx, |app, cx| {
                                if app.generation.load(Ordering::Relaxed) != generation {
                                    return;
                                }
                                match selection {
                                    Ok(Ok(Some(mut paths))) if !paths.is_empty() => {
                                        let path = paths.remove(0);
                                        let item = id.clone();
                                        app.image_task(&id, "Images", Vec::new(), cx, move |client| {
                                            let bytes =
                                                std::fs::read(path).map_err(|e| Error::Refused(e.to_string()))?;
                                            client.set_item_image(&item, &kind, &bytes)
                                        });
                                    }
                                    Ok(Ok(_)) => {}
                                    _ => {
                                        app.notice = "Could not open the file picker".into();
                                        cx.notify();
                                    }
                                }
                            });
                        })
                        .detach();
                    })),
                ),
        );
        if providers.len() > 1 {
            let provider = edits.get("Provider").and_then(Value::as_str).unwrap_or_default();
            view = view.child(
                div()
                    .mt_3()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(Self::dropdown(
                        "image-provider".into(),
                        providers,
                        provider.to_owned(),
                        |app, provider: String| {
                            app.content.admin_edits.insert("Provider".into(), provider.into());
                            app.content.server_data["RemoteImages"] = Value::Null;
                        },
                        cx,
                    ))
                    .child(
                        Checkbox::new("image-languages")
                            .label("All languages")
                            .checked(edits.get("AllLanguages") == Some(&Value::Bool(true)))
                            .on_click(cx.listener(|app, on: &bool, _, cx| {
                                app.content.admin_edits.insert("AllLanguages".into(), (*on).into());
                                app.content.server_data["RemoteImages"] = Value::Null;
                                cx.notify();
                            })),
                    )
                    .child(
                        button("find-images", "Search")
                            .on_click(cx.listener(move |app, _, _, cx| app.find_images(&find_id, 0, cx))),
                    ),
            );
        }
        if let Some(found) = data["RemoteImages"]["Images"].as_array() {
            let mut results = div().mt_3().flex().flex_wrap().gap_3();
            for (n, image) in found.iter().enumerate() {
                let text = |key: &str| image[key].as_str().filter(|text| !text.is_empty());
                let Some(url) = text("Url").map(str::to_owned) else {
                    continue;
                };
                let title = [text("ProviderName"), text("Language")]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · ");
                let kind = text("Type").unwrap_or_default().to_owned();
                let id = id.to_owned();
                results = results.child(
                    card(Some(text("ThumbnailUrl").unwrap_or(&url).to_owned()), title, image)
                        .id(("remote-image", n))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0x404040)))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            let path = format!("Items/{id}/RemoteImages/Download");
                            let query = [("type".to_owned(), kind.clone()), ("imageUrl".to_owned(), url.clone())];
                            app.image_task(&id, "Images", Vec::new(), cx, move |client| {
                                client.request("POST", &path, &query, None).map(drop)
                            });
                        })),
                );
            }
            view = view.child(if found.is_empty() {
                div().mt_3().child("No images found")
            } else {
                results
            });
            let start = edits.get("Start").and_then(Value::as_u64).unwrap_or_default();
            let total = data["RemoteImages"]["TotalRecordCount"].as_u64().unwrap_or_default();
            let mut pages = div().mt_3().flex().gap_3();
            for (label, to) in [
                ("Previous", start.checked_sub(REMOTE_LIMIT)),
                ("Next", Some(start + REMOTE_LIMIT).filter(|to| *to < total)),
            ] {
                if let Some(to) = to {
                    let id = id.to_owned();
                    pages = pages.child(
                        button(label, label).on_click(cx.listener(move |app, _, _, cx| app.find_images(&id, to, cx))),
                    );
                }
            }
            view = view.child(pages);
        }
        view.children(self.loading.then(|| div().mt_3().child("Loading...")))
            .into_any_element()
    }
}
