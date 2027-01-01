use super::*;
use crate::ui::{button, check_box};
use gpui_kit::{assets::IconName, component::button::Button};
use jfc_core::api::{Error, ImageKind, ImageOptions};
use serde_json::Value;

pub(super) const KINDS: &[(ImageKind, &str)] = &[
    (ImageKind::Primary, texts!("Primary")),
    (ImageKind::Backdrop, texts!("Backdrop")),
    (ImageKind::Logo, texts!("Logo")),
    (ImageKind::Thumb, texts!("Thumb")),
    (ImageKind::Banner, texts!("Banner")),
    (ImageKind::Art, texts!("Art")),
    (ImageKind::Disc, texts!("Disc")),
    (ImageKind::Box, texts!("Box")),
    (ImageKind::BoxRear, texts!("Box rear")),
    (ImageKind::Menu, texts!("Menu")),
];
const REMOTE_LIMIT: u64 = 24;

/// The address of the small form of a remote image.
pub(super) fn preview(image: &Value) -> Option<String> {
    let text = |key: &str| image[key].as_str().filter(|text| !text.is_empty());
    let url = text("Url")?;
    Some(text("ThumbnailUrl").unwrap_or(url).to_owned())
}

/// How the server calls an image of a title. Backdrops have a number.
pub(super) fn image_path(kind: &str, index: Option<u64>) -> String {
    match index {
        Some(index) => format!("{kind}/{index}"),
        None => kind.to_owned(),
    }
}

impl Desktop {
    /// The address of an image that a title has.
    pub(super) fn own_image(&self, id: &str, kind: ImageKind, image: &Value, width: u32) -> Option<String> {
        let format = if matches!(kind, ImageKind::Logo | ImageKind::Art | ImageKind::Disc) {
            "Png"
        } else {
            "Jpg"
        };
        let options = ImageOptions {
            tag: image["ImageTag"].as_str().map(str::to_owned),
            index: image["ImageIndex"].as_u64().map(|index| index as u32),
            max_width: Some(width),
            format: Some(format.into()),
            ..Default::default()
        };
        self.client.as_ref()?.image_url(id, kind, &options).ok()
    }

    pub(super) fn move_backdrop(&mut self, id: &str, index: u64, to: u64, cx: &mut Context<Self>) {
        let path = format!("Items/{id}/Images/Backdrop/{index}/Index");
        self.image_task(id, "Images", Vec::new(), cx, move |client| {
            let query = [("newIndex".to_owned(), to.to_string())];
            client.request("POST", &path, &query, None).map(drop)
        });
    }

    pub(super) fn delete_image(&mut self, id: &str, image: &str, cx: &mut Context<Self>) {
        let path = format!("Items/{id}/Images/{image}");
        self.image_task(id, "Images", Vec::new(), cx, move |client| {
            client.request("DELETE", &path, &[], None).map(drop)
        });
    }

    /// The server loads an image of a provider and gives it to the title.
    pub(super) fn take_image(&mut self, id: &str, kind: String, url: String, cx: &mut Context<Self>) {
        let path = format!("Items/{id}/RemoteImages/Download");
        let query = [("type".to_owned(), kind), ("imageUrl".to_owned(), url)];
        self.image_task(id, "Images", Vec::new(), cx, move |client| {
            client.request("POST", &path, &query, None).map(drop)
        });
    }

    pub(super) fn upload_image(&mut self, id: &str, kind: String, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.pick_file(t!("Choose image"), cx, move |app, path, cx| {
            let item = id.clone();
            app.image_task(&id, "Images", Vec::new(), cx, move |client| {
                let bytes = std::fs::read(&*path).map_err(|e| Error::Refused(e.to_string()))?;
                client.set_item_image(&item, &kind, &bytes)
            });
        });
    }

    fn image_task(
        &mut self,
        id: &str,
        list: &'static str,
        query: Vec<(String, String)>,
        cx: &mut Context<Self>,
        run: impl FnOnce(&Client) -> jfc_core::api::Result<()> + Send + 'static,
    ) {
        let path = format!("Items/{id}/{list}");
        self.page_task(list, cx, move |client| {
            run(client)?;
            client.request("GET", &path, &query, None)
        });
    }

    /// Asks for the remote images from `start` on that the user has chosen.
    pub(super) fn images_query(&self, start: u64) -> Vec<(String, String)> {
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
        query
    }

    /// Where the next part of the remote images starts.
    pub(super) fn next_images(&self) -> Option<usize> {
        let start = self.content.admin_edits.get("Start").and_then(Value::as_u64)? + REMOTE_LIMIT;
        let total = self.content.server_data["RemoteImages"]["TotalRecordCount"].as_u64()?;
        (start < total && !self.loading).then_some(start as usize)
    }

    fn find_images(&mut self, id: &str, start: u64, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.content.admin_edits.insert("Start".into(), start.into());
        if let Some(next) = self.take_next(start as usize) {
            self.content.server_data["RemoteImages"] = next.server_data;
            return cx.notify();
        }
        self.stop_loading();
        self.next = None;
        let query = self.images_query(start);
        self.image_task(id, "RemoteImages", query, cx, |_| Ok(()));
    }

    pub(super) fn image_editor(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let data = &self.content.server_data;
        let edits = &self.content.admin_edits;
        let mut view = self.item_page("image-editor", cx);
        if data.is_null() {
            return view
                .children(self.loading.then_some(t!("Loading...")))
                .into_any_element();
        }
        let card = |url: Option<String>, title: String, image: &Value| {
            let size = match (image["Width"].as_u64(), image["Height"].as_u64()) {
                (Some(width), Some(height)) if width > 0 && height > 0 => format!("{width} x {height}"),
                _ => t!("Unknown size").into(),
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
                .bg(raise(0x202020))
                .child(
                    div()
                        .h(rems(9.2))
                        .flex()
                        .items_center()
                        .justify_center()
                        .children(missing.then_some(t!("No preview")))
                        .children(url.and_then(|url| self.artwork(url)).map(|image| {
                            img(image)
                                .size_full()
                                .max_h_full()
                                .rounded_md()
                                .object_fit(ObjectFit::Contain)
                        })),
                )
                .child(div().text_sm().truncate().child(title))
                .child(div().text_xs().opacity(faint(0.7)).child(size))
        };
        let images = data["Images"].as_array().map(Vec::as_slice).unwrap_or_default();
        let backdrops = images.iter().filter(|image| image["ImageType"] == "Backdrop").count() as u64;
        let mut current = div().flex().flex_wrap().gap_3();
        for &(kind, name) in KINDS {
            let kind_name = format!("{kind:?}");
            for image in images.iter().filter(|image| image["ImageType"] == kind_name.as_str()) {
                let index = image["ImageIndex"].as_u64();
                let url = self.own_image(id, kind, image, 480);
                let title = match index {
                    Some(index) if backdrops > 1 => format!("{} {}", t(name), index + 1),
                    _ => t(name).to_owned(),
                };
                let target = image_path(&kind_name, index);
                let confirm = edits.get("Delete").and_then(Value::as_str) == Some(&target);
                let mut actions = div().mt_1().flex().gap_2();
                if let Some(index) = index.filter(|_| kind == ImageKind::Backdrop) {
                    for (label, icon, to) in [
                        (texts!("Move left"), IconName::ChevronLeft, index.checked_sub(1)),
                        (
                            texts!("Move right"),
                            IconName::ChevronRight,
                            Some(index + 1).filter(|to| *to < backdrops),
                        ),
                    ] {
                        let Some(to) = to else { continue };
                        let id = id.to_owned();
                        actions = actions.child(
                            Button::new(SharedString::from(format!("{label}-{index}")))
                                .icon(icon)
                                .tooltip(t(label))
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.content.admin_edits.remove("Delete");
                                    app.move_backdrop(&id, index, to, cx);
                                })),
                        );
                    }
                }
                let id = id.to_owned();
                actions = actions.child(
                    Button::new(SharedString::from(format!("delete-{target}")))
                        .label(if confirm { t!("Confirm delete") } else { t!("Delete") })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if !confirm {
                                app.content.admin_edits.insert("Delete".into(), target.as_str().into());
                                cx.notify();
                                return;
                            }
                            app.content.admin_edits.remove("Delete");
                            app.delete_image(&id, &target, cx);
                        })),
                );
                current = current.child(card(url, title, image).child(actions));
            }
        }
        view = view.child(if images.is_empty() {
            div().child(t!("No images"))
        } else {
            current
        });

        let kind = edits
            .get("Type")
            .and_then(Value::as_str)
            .unwrap_or("Primary")
            .to_owned();
        let mut providers = vec![(String::new(), t!("All providers").to_owned())];
        for provider in data["Providers"].as_array().into_iter().flatten() {
            let supported = provider["SupportedImages"].as_array();
            if let Some(name) = provider["Name"].as_str()
                && supported.is_some_and(|kinds| kinds.iter().any(|k| *k == kind.as_str()))
            {
                providers.push((name.to_owned(), name.to_owned()));
            }
        }
        let [find_id, upload_id] = [id.to_owned(), id.to_owned()];
        view = view
            .child(headed(
                Part::FormHeading,
                div().mt_5().mb_2().text_lg(),
                t!("Add image"),
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(Self::dropdown(
                        "image-type".into(),
                        KINDS
                            .iter()
                            .map(|(kind, name)| (format!("{kind:?}"), t(name).to_owned()))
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
                        button("upload-image", t!("Upload")).on_click(cx.listener(move |app, _, _, cx| {
                            app.upload_image(&upload_id, kind.clone(), cx);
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
                        check_box("image-languages", t!("All languages"))
                            .checked(edits.get("AllLanguages") == Some(&Value::Bool(true)))
                            .on_click(cx.listener(|app, on: &bool, _, cx| {
                                app.content.admin_edits.insert("AllLanguages".into(), (*on).into());
                                app.content.server_data["RemoteImages"] = Value::Null;
                                cx.notify();
                            })),
                    )
                    .child(
                        button("find-images", t!("Search"))
                            .on_click(cx.listener(move |app, _, _, cx| app.find_images(&find_id, 0, cx))),
                    ),
            );
        }
        if let Some(found) = data["RemoteImages"]["Images"].as_array() {
            let mut results = div().mt_3().flex().flex_wrap().gap_3();
            for (n, image) in found.iter().enumerate() {
                let text = |key: &str| image[key].as_str().filter(|text| !text.is_empty());
                let (Some(url), Some(preview)) = (text("Url").map(str::to_owned), preview(image)) else {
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
                    card(Some(preview), title, image)
                        .id(("remote-image", n))
                        .cursor_pointer()
                        .hover(|s| s.bg(raise_more(0x404040)))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.take_image(&id, kind.clone(), url.clone(), cx);
                        })),
                );
            }
            view = view.child(if found.is_empty() {
                div().mt_3().child(t!("No images found"))
            } else {
                results
            });
            let start = edits.get("Start").and_then(Value::as_u64).unwrap_or_default();
            let total = data["RemoteImages"]["TotalRecordCount"].as_u64().unwrap_or_default();
            let mut pages = div().mt_3().flex().gap_3();
            for (label, to) in [
                (texts!("Previous"), start.checked_sub(REMOTE_LIMIT)),
                (texts!("Next"), Some(start + REMOTE_LIMIT).filter(|to| *to < total)),
            ] {
                if let Some(to) = to {
                    let id = id.to_owned();
                    pages = pages.child(
                        button(label, t(label))
                            .on_click(cx.listener(move |app, _, _, cx| app.find_images(&id, to, cx))),
                    );
                }
            }
            view = view.child(pages);
        }
        view.children(self.loading.then(|| div().mt_3().child(t!("Loading..."))))
            .into_any_element()
    }
}
