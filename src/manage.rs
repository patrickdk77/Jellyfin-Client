use super::*;
use crate::{
    media::Dialog,
    ui::{button, check_box},
};
use gpui_kit::{
    assets::IconName,
    component::{
        input::Input,
        menu::{PopupMenu, PopupMenuItem},
    },
};
use jfc_core::api::ExternalId;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

pub(super) struct Refresh {
    pub(super) items: Vec<Item>,
    pub(super) mode: &'static str,
    pub(super) images: bool,
    pub(super) trickplay: bool,
}

impl Refresh {
    /// Whether some of the titles can have trickplay pictures.
    pub(super) fn has_trickplay(&self) -> bool {
        self.items.iter().any(|item| {
            matches!(
                item.kind.as_str(),
                "Movie" | "Series" | "Season" | "Episode" | "Video" | "MusicVideo" | "CollectionFolder"
            )
        })
    }
}

pub(super) struct Identify {
    item: Item,
    ids: Vec<ExternalId>,
    searching: bool,
    results: Result<Vec<Value>, String>,
    picked: Option<usize>,
    images: bool,
}

/// Whether the year helps to find a title of this kind.
pub(super) fn has_year(kind: &str) -> bool {
    !matches!(kind, "Person" | "BoxSet")
}

/// What the providers search for. The fields are "Name", "Year" and one "id-" for each provider.
pub(super) fn identify_query<T: AsRef<str>>(fields: impl IntoIterator<Item = (T, SharedString)>) -> Value {
    let mut search = json!({"ProviderIds": {}});
    for (key, value) in fields {
        let (key, value) = (key.as_ref(), value.trim());
        if value.is_empty() {
            continue;
        }
        if let Some(id) = key.strip_prefix("id-") {
            search["ProviderIds"][id] = value.into();
        } else if key == "Year" {
            search["Year"] = value.parse::<i32>().ok().into();
        } else {
            search["Name"] = value.into();
        }
    }
    search
}

/// A file that the user has picked. Android gives the app a copy of it in a folder of its own, which goes with this.
pub(super) struct Picked(pub(super) PathBuf);

impl std::ops::Deref for Picked {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Picked {
    fn drop(&mut self) {
        let folder = self
            .0
            .parent()
            .filter(|folder| cfg!(target_os = "android") && is_copy(folder));
        if let Some(folder) = folder {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

fn is_copy(folder: &Path) -> bool {
    let name = folder.file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| name.starts_with("gpui-import-"))
}

/// Deletes the copies in the cache that nobody has taken, like after the end of the app.
#[cfg(any(test, target_os = "android"))]
pub(super) fn forget_picked(cache: &Path) {
    let folders = std::fs::read_dir(cache).into_iter().flatten().flatten();
    for folder in folders.map(|folder| folder.path()).filter(|folder| is_copy(folder)) {
        let _ = std::fs::remove_dir_all(folder);
    }
}

impl Desktop {
    pub(super) fn run_task<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        run: impl FnOnce(Client) -> jfc_core::api::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let Some(client) = self.client.clone() else { return };
        let profile = self.cache_dir.clone();
        let task = cx.background_spawn(async move { run(client) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.client.is_none() || !Arc::ptr_eq(&profile, &app.cache_dir) {
                    return;
                }
                match result {
                    Ok(value) => done(app, value, cx),
                    Err(e) => app.notice = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn page_task(
        &mut self,
        key: &'static str,
        cx: &mut Context<Self>,
        run: impl FnOnce(&Client) -> jfc_core::api::Result<Value> + Send + 'static,
    ) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.notice.clear();
        let generation = self.generation.load(Ordering::Relaxed);
        self.run_task(
            cx,
            move |client| Ok(run(&client)),
            move |app, result, _| {
                let current = app.generation.load(Ordering::Relaxed) == generation;
                if current {
                    app.loading = false;
                }
                match result {
                    Ok(value) if current => {
                        app.content.server_data[key] = value;
                        app.tv_saved();
                    }
                    Ok(_) => {}
                    Err(e) => app.notice = e.to_string(),
                }
            },
        );
    }

    /// Opens the file picker. `done` gets the file.
    pub(super) fn pick_file(
        &self,
        prompt: &'static str,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Picked, &mut Context<Self>) + 'static,
    ) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        let generation = self.generation.load(Ordering::Relaxed);
        cx.spawn(async move |this, cx| {
            let selection = picker.await;
            let has_failed = !matches!(selection, Ok(Ok(_)));
            let paths = selection.ok().and_then(|paths| paths.ok().flatten());
            // Its copy goes also when nobody takes it.
            let file = paths.into_iter().flatten().next().map(Picked);
            let _ = this.update(cx, |app, cx| {
                if app.generation.load(Ordering::Relaxed) != generation {
                    return;
                }
                match file {
                    Some(file) if !phone::is_phone() => return done(app, file, cx),
                    // Another order can be on its way since then.
                    Some(file) if app.phone_is_free() => {
                        done(app, file, cx);
                        app.phone_sends_file();
                    }
                    _ if has_failed => app.notice = t!("Could not open the file picker").into(),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn item_page(&self, id: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id((id, self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .child(
                div()
                    .flex()
                    .gap_4()
                    .items_center()
                    .mb_4()
                    .child(button("back", t!("Back")).on_click(cx.listener(|app, _, _, cx| app.back(cx))))
                    .child(headed(
                        Part::FormHeading,
                        div().text_xl().flex_1().truncate(),
                        self.content.server_data["Item"]["Name"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned(),
                    )),
            )
    }

    pub(super) fn file_row(title: String, detail: String) -> Div {
        div()
            .mb_2()
            .p_3()
            .flex()
            .items_center()
            .gap_3()
            .rounded_md()
            .bg(raise(0x202020))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(title))
                    .child(div().text_xs().opacity(faint(0.7)).truncate().child(detail)),
            )
    }

    pub(super) fn manage_actions(&self, items: &[Item], card: bool) -> Vec<(&'static str, IconName)> {
        let mut actions = Vec::new();
        if self.policy.is_administrator || self.policy.enable_collection_management {
            if items.iter().all(|item| {
                matches!(
                    item.kind.as_str(),
                    "Movie"
                        | "Series"
                        | "Season"
                        | "Episode"
                        | "Video"
                        | "MusicVideo"
                        | "MusicAlbum"
                        | "MusicArtist"
                        | "Book"
                        | "AudioBook"
                )
            }) {
                actions.push((texts!("Add to collection"), IconName::FolderPlus));
            }
            if card && self.content.item.as_ref().is_some_and(|i| i.kind == "BoxSet") {
                actions.push((texts!("Remove from collection"), IconName::FolderMinus));
            }
        }
        if self.policy.is_administrator {
            if let [item] = items
                && matches!(
                    item.kind.as_str(),
                    "Movie"
                        | "Trailer"
                        | "Series"
                        | "BoxSet"
                        | "Person"
                        | "Book"
                        | "MusicAlbum"
                        | "MusicArtist"
                        | "MusicVideo"
                )
            {
                actions.push((texts!("Identify"), IconName::FileSearch));
            }
            if !items.iter().any(|item| {
                matches!(
                    item.kind.as_str(),
                    "Program" | "TvChannel" | "RemoteTrailer" | "UserView"
                )
            }) {
                if let [item] = items {
                    actions.push((texts!("Edit metadata"), IconName::Pencil));
                    if item.kind != "Photo" {
                        actions.push((texts!("Edit images"), IconName::Image));
                    }
                }
                actions.push((texts!("Refresh metadata"), IconName::RefreshCw));
            }
        }
        if (self.policy.is_administrator || self.policy.enable_subtitle_management)
            && let [item] = items
            && matches!(
                item.kind.as_str(),
                "Movie" | "Episode" | "Video" | "MusicVideo" | "Trailer"
            )
            && item.location_type.as_deref() != Some("Virtual")
        {
            actions.push((texts!("Edit subtitles"), IconName::Captions));
        }
        if (self.policy.is_administrator || self.policy.enable_lyric_management)
            && let [item] = items
            && item.kind == "Audio"
        {
            actions.push((texts!("Edit lyrics"), IconName::MicVocal));
        }
        if items.iter().all(|item| item.can_delete) && !self.is_away() {
            actions.push((texts!("Delete"), IconName::Trash));
        }
        actions
    }

    pub(super) fn manage_menu(
        mut menu: PopupMenu,
        app: WeakEntity<Self>,
        id: &str,
        at: Option<(usize, usize)>,
        actions: &[(&'static str, IconName)],
    ) -> PopupMenu {
        if !actions.is_empty() && !menu.is_empty() {
            menu = menu.separator();
        }
        for &(label, icon) in actions {
            let (app, id) = (app.clone(), id.to_owned());
            menu = menu.item(PopupMenuItem::new(t(label)).icon(icon).on_click(move |_, window, cx| {
                let _ = app.update(cx, |app, cx| {
                    if let Some(at) = app.place_of(&id, at)
                        && let Some(item) = app.media_item(at).cloned()
                    {
                        app.media_action(label, vec![item], at.is_none(), window, cx);
                    }
                });
            }));
        }
        menu
    }

    pub(super) fn manage_action(&mut self, label: &str, items: &[Item], cx: &mut Context<Self>) -> bool {
        match label {
            "Delete" => {
                self.show_dialog(Dialog::Delete(items.to_vec()), cx);
                self.tv_aim_again();
            }
            "Edit metadata" => self.go(Page::Metadata(items[0].id.clone()), cx),
            "Edit subtitles" => self.go(Page::Subtitles(items[0].id.clone()), cx),
            "Edit lyrics" => self.go(Page::Lyrics(items[0].id.clone()), cx),
            "Edit images" => self.go(Page::Images(items[0].id.clone()), cx),
            "Refresh metadata" => {
                let refresh = Refresh {
                    items: items.to_vec(),
                    mode: "scan",
                    images: false,
                    trickplay: false,
                };
                self.show_dialog(Dialog::Refresh(refresh), cx);
            }
            "Identify" if is_tv() || phone::is_phone() => self.go(Page::Identify(items[0].id.clone()), cx),
            "Identify" => {
                let item = items[0].clone();
                let id = item.id.clone();
                let page = self.page.clone();
                self.run_task(
                    cx,
                    move |client| client.external_ids(&id),
                    move |app, ids, _| {
                        if app.page == page {
                            app.media_dialog = Some(Dialog::Identify(Box::new(Identify {
                                item,
                                ids,
                                searching: false,
                                results: Ok(Vec::new()),
                                picked: None,
                                images: true,
                            })));
                        }
                    },
                );
            }
            "Remove from collection" => {
                if let Page::Details(id) = &self.page {
                    let id = id.clone();
                    let ids = items.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
                    self.server_action(cx, move |client| client.change_collection(&id, &ids, false));
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn refresh_panel(
        &self,
        panel: Stateful<Div>,
        refresh: &Refresh,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut panel = panel
            .child(headed(Part::DialogHeading, div().text_xl(), t!("Refresh metadata")))
            .child(
                Self::media_selector(
                    t!("Mode"),
                    vec![
                        ("scan", t!("Scan for new and updated files").into()),
                        ("missing", t!("Search for missing metadata").into()),
                        ("all", t!("Replace all metadata").into()),
                    ],
                    refresh.mode,
                    |app, mode| {
                        if let Some(Dialog::Refresh(refresh)) = &mut app.media_dialog {
                            refresh.mode = mode;
                        }
                    },
                    cx,
                )
                .flex_wrap(),
            );
        if refresh.mode != "scan" {
            panel = panel.child(
                check_box("refresh-images", t!("Replace existing images"))
                    .checked(refresh.images)
                    .on_click(cx.listener(|app, on: &bool, _, cx| {
                        if let Some(Dialog::Refresh(refresh)) = &mut app.media_dialog {
                            refresh.images = *on;
                        }
                        cx.notify();
                    })),
            );
            if refresh.has_trickplay() {
                panel = panel.child(
                    check_box("refresh-trickplay", t!("Replace existing trickplay images"))
                        .checked(refresh.trickplay)
                        .on_click(cx.listener(|app, on: &bool, _, cx| {
                            if let Some(Dialog::Refresh(refresh)) = &mut app.media_dialog {
                                refresh.trickplay = *on;
                            }
                            cx.notify();
                        })),
                );
            }
        }
        panel.child(
            button("refresh-items", t!("Refresh"))
                .flex_shrink_0()
                .on_click(cx.listener(|app, _, _, cx| {
                    let Some(Dialog::Refresh(refresh)) = app.media_dialog.take() else {
                        return;
                    };
                    app.refresh_items(refresh, cx);
                })),
        )
    }

    pub(super) fn refresh_items(&mut self, refresh: Refresh, cx: &mut Context<Self>) {
        self.run_task(
            cx,
            move |client| {
                let full = refresh.mode != "scan";
                refresh.items.iter().try_for_each(|item| {
                    client.refresh_item(
                        &item.id,
                        if full { "FullRefresh" } else { "Default" },
                        refresh.mode == "all",
                        full && refresh.images,
                        full && refresh.trickplay,
                    )
                })
            },
            |app, (), _| {
                app.tell(t!("Refresh queued"));
                app.selected_items.clear();
            },
        );
    }

    pub(super) fn identify_panel(
        &self,
        panel: Stateful<Div>,
        identify: &Identify,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let item = &identify.item;
        let mut panel = panel.child(headed(
            Part::DialogHeading,
            div().text_xl(),
            t!("Identify %{name}", name = item.name),
        ));
        let mut fields = vec![("Name".to_owned(), t!("Name").to_owned(), item.name.clone())];
        if has_year(&item.kind) {
            let year = item.production_year.map(|y| y.to_string()).unwrap_or_default();
            fields.push(("Year".into(), t!("Year").into(), year));
        }
        fields.extend(identify.ids.iter().map(|id| {
            let kind = id.kind.as_deref().unwrap_or_default();
            (
                format!("id-{}", id.key),
                t!("%{provider} ID", provider = format!("{} {kind}", id.name).trim()),
                String::new(),
            )
        }));
        let mut inputs = Vec::new();
        for (key, label, initial) in fields {
            let input = window.use_keyed_state(
                SharedString::from(format!("identify-{}-{key}", item.id)),
                cx,
                |window, cx| InputState::new(window, cx).default_value(initial),
            );
            panel = panel.child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_3()
                    .child(div().w(rems(11.)).flex_shrink_0().child(label))
                    .child(div().flex_1().child(Part::Field.on(Input::new(&input)))),
            );
            inputs.push((key, input));
        }
        panel = panel.child(
            button(
                "identify-search",
                if identify.searching {
                    t!("Searching...")
                } else {
                    t!("Search")
                },
            )
            .flex_shrink_0()
            .on_click(cx.listener(move |app, _, _, cx| {
                let Some(Dialog::Identify(identify)) = &mut app.media_dialog else {
                    return;
                };
                if identify.searching {
                    return;
                }
                let fields = inputs.iter().map(|(key, input)| (key.as_str(), input.read(cx).value()));
                let search = identify_query(fields);
                identify.searching = true;
                identify.picked = None;
                let id = identify.item.id.clone();
                let kind = identify.item.kind.clone();
                let searched = id.clone();
                app.run_task(
                    cx,
                    move |client| Ok(client.identify(&id, &kind, search).map_err(|e| e.to_string())),
                    move |app, results, _| {
                        if let Some(Dialog::Identify(identify)) = &mut app.media_dialog
                            && identify.item.id == searched
                        {
                            identify.searching = false;
                            identify.results = match results {
                                Ok(found) if found.is_empty() => Err(t!("No results").into()),
                                results => results,
                            };
                        }
                    },
                );
            })),
        );
        let results = match &identify.results {
            Ok(results) if results.is_empty() => return panel,
            Ok(results) => results,
            Err(e) => return panel.child(e.clone()),
        };
        panel = panel.child(
            div()
                .flex()
                .flex_wrap()
                .flex_shrink_0()
                .gap_3()
                .children(results.iter().enumerate().map(|(n, result)| {
                    let text = |key: &str| result[key].as_str().unwrap_or_default().to_owned();
                    let image = result["ImageUrl"]
                        .as_str()
                        .filter(|url| !url.is_empty())
                        .and_then(|url| self.artwork(url.to_owned()));
                    div()
                        .id(("identity", n))
                        .w(rems(6.6))
                        .p_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(raise_more(0x404040)))
                        .when(identify.picked == Some(n), |d| d.bg(raise_more(0x505050)))
                        .child(
                            div()
                                .h(rems(9.2))
                                .rounded_md()
                                .bg(raise(0x292929))
                                .children(image.map(|i| {
                                    img(i)
                                        .size_full()
                                        .max_h_full()
                                        .rounded_md()
                                        .object_fit(ObjectFit::Contain)
                                })),
                        )
                        .child(div().text_sm().line_clamp(2).child(text("Name")))
                        .children(
                            result["ProductionYear"]
                                .as_i64()
                                .map(|year| div().text_xs().child(year.to_string())),
                        )
                        .child(div().text_xs().opacity(faint(0.7)).child(text("SearchProviderName")))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(Dialog::Identify(identify)) = &mut app.media_dialog {
                                identify.picked = Some(n);
                            }
                            cx.notify();
                        }))
                })),
        );
        if identify.picked.is_none() {
            return panel;
        }
        panel
            .child(
                check_box("identify-images", t!("Replace existing images"))
                    .checked(identify.images)
                    .on_click(cx.listener(|app, on: &bool, _, cx| {
                        if let Some(Dialog::Identify(identify)) = &mut app.media_dialog {
                            identify.images = *on;
                        }
                        cx.notify();
                    })),
            )
            .child(
                button("identify-apply", t!("Apply"))
                    .flex_shrink_0()
                    .on_click(cx.listener(|app, _, _, cx| {
                        let Some(Dialog::Identify(identify)) = app.media_dialog.take() else {
                            return;
                        };
                        let Identify {
                            item,
                            picked: Some(n),
                            results: Ok(mut results),
                            images,
                            ..
                        } = *identify
                        else {
                            return;
                        };
                        app.apply_identity(item.id.clone(), &item.name, results.swap_remove(n), images, cx);
                    })),
            )
    }

    /// Gives a title what a provider knows about one of the results.
    pub(super) fn apply_identity(
        &mut self,
        id: String,
        name: &str,
        result: Value,
        images: bool,
        cx: &mut Context<Self>,
    ) {
        let page = self.page.clone();
        self.notice = t!("Identifying %{name}", name = name);
        self.run_task(
            cx,
            move |client| client.apply_identity(&id, &result, images),
            move |app, (), cx| {
                if app.page == page {
                    app.refresh_behind(cx);
                }
                app.notice = t!("Identified").into();
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{forget_picked, identify_query};
    use serde_json::json;

    #[test]
    fn a_copy_of_a_picked_file_does_not_stay_in_the_cache() {
        let cache = tempfile::tempdir().unwrap();
        for folder in ["gpui-import-1", "gpui-import-2", "pictures"] {
            std::fs::create_dir(cache.path().join(folder)).unwrap();
            std::fs::write(cache.path().join(folder).join("film.mkv"), "x").unwrap();
        }
        forget_picked(cache.path());
        let rest: Vec<_> = std::fs::read_dir(cache.path()).unwrap().flatten().collect();
        assert_eq!(rest.len(), 1);
        assert!(cache.path().join("pictures/film.mkv").exists());
        // There is no cache yet.
        forget_picked(&cache.path().join("none"));
    }

    #[test]
    fn a_search_has_only_the_fields_that_are_not_empty() {
        let search = |fields: &[(&str, &'static str)]| {
            identify_query(fields.iter().map(|(key, value)| (key.to_string(), (*value).into())))
        };
        let name = search(&[("Name", " Film "), ("Year", ""), ("id-Imdb", "  ")]);
        assert_eq!(name, json!({"Name": "Film", "ProviderIds": {}}));
        let number = search(&[("Name", ""), ("Year", "2019"), ("id-Imdb", "tt1")]);
        assert_eq!(number, json!({"Year": 2019, "ProviderIds": {"Imdb": "tt1"}}));
        // A year that is no number is left to the server.
        assert_eq!(search(&[("Year", "soon")])["Year"], json!(null));
    }
}
