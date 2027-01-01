use super::*;
use crate::ui::{button, delete_button};
use gpui_kit::{
    assets::IconName,
    component::{
        Icon,
        input::Input,
        menu::{PopupMenu, PopupMenuItem},
    },
};
#[cfg(not(target_os = "android"))]
use std::io::{Read, Write};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) enum Dialog {
    Info(Box<Item>),
    Filters(FilterOptions, Box<[String; 10]>),
    Queue(Vec<Item>),
    Devices(Vec<serde_json::Value>),
    Lists(&'static str, Vec<String>, Vec<Item>),
    Delete(Vec<Item>),
    Ask(tv::Question),
    Download(Box<downloads::Wanted>),
    Refresh(manage::Refresh),
    Identify(Box<manage::Identify>),
}

pub(super) struct Download {
    progress: String,
    cancel: Arc<AtomicBool>,
}

impl Download {
    /// How far it is.
    pub(super) fn text(&self) -> String {
        self.progress.clone()
    }

    pub(super) fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// What a library has to filter by, for the first seven of `browse::FACETS`.
pub(super) type FilterOptions = Box<[Vec<(String, String)>; 7]>;

/// What one of `browse::FACETS` can be set to. The first choice switches it off.
pub(super) fn filter_choices(
    index: usize,
    options: &[Vec<(String, String)>; 7],
    kind: Option<&str>,
) -> Vec<(String, String)> {
    let features = [
        ("hasTrailer=true", texts!("Trailer")),
        ("hasSpecialFeature=true", texts!("Special features")),
        ("hasThemeSong=true", texts!("Theme song")),
        ("hasThemeVideo=true", texts!("Theme video")),
        ("hasSubtitles=true", texts!("Subtitles")),
    ];
    let fixed: &[(&str, &'static str)] = match (browse::FACETS[index].0, kind) {
        ("Status", Some("Series")) => &[
            ("Continuing", texts!("Continuing")),
            ("Ended", texts!("Ended")),
            ("Unreleased", texts!("Unreleased")),
        ],
        ("Video", Some("Movie" | "Episode")) => &[
            ("is4K=true", "4K"),
            ("isHd=true", "HD"),
            ("isHd=false", "SD"),
            ("is3D=true", "3D"),
            ("videoTypes=BluRay", texts!("Blu-ray")),
            ("videoTypes=Dvd", "DVD"),
        ],
        ("Features", Some("Movie")) => &features,
        ("Features", Some("Series")) => &features[..4],
        _ => &[],
    };
    std::iter::once((String::new(), t!("All").into()))
        .chain(options.get(index).into_iter().flatten().cloned())
        .chain(
            fixed
                .iter()
                .map(|(value, name)| (value.to_string(), t(name).to_string())),
        )
        .collect()
}

pub(super) fn media_fields(data: &serde_json::Value) -> Vec<(&'static str, String)> {
    let mut fields = Vec::new();
    for (key, label) in [
        ("Container", texts!("Container")),
        ("Size", texts!("Size")),
        ("DisplayTitle", texts!("Title")),
        ("Language", texts!("Language")),
        ("Codec", texts!("Codec")),
        ("CodecTag", texts!("Codec tag")),
        ("IsAVC", "AVC"),
        ("Profile", texts!("Profile")),
        ("Level", texts!("Level")),
        ("Width", texts!("Resolution")),
        ("AspectRatio", texts!("Aspect ratio")),
        ("IsAnamorphic", texts!("Anamorphic")),
        ("IsInterlaced", texts!("Interlaced")),
        ("RealFrameRate", texts!("Framerate")),
        ("ChannelLayout", texts!("Layout")),
        ("Channels", texts!("Channels")),
        ("BitRate", texts!("Bitrate")),
        ("BitDepth", texts!("Bit depth")),
        ("SampleRate", texts!("Sample rate")),
        ("VideoRange", texts!("Video range")),
        ("VideoRangeType", texts!("Video range type")),
        ("ColorSpace", texts!("Color space")),
        ("ColorTransfer", texts!("Color transfer")),
        ("ColorPrimaries", texts!("Color primaries")),
        ("PixelFormat", texts!("Pixel format")),
        ("RefFrames", texts!("Ref frames")),
        ("IsDefault", texts!("Default")),
        ("IsForced", texts!("Forced")),
        ("IsHearingImpaired", texts!("Hearing impaired")),
        ("IsExternal", texts!("External")),
        ("IsTextSubtitleStream", texts!("Text subtitle")),
        ("DvProfile", texts!("Dolby Vision profile")),
        ("DvLevel", texts!("Dolby Vision level")),
    ] {
        let mut value = &data[key];
        if value.is_null() {
            value = match key {
                "DisplayTitle" => &data["Title"],
                "RealFrameRate" => &data["AverageFrameRate"],
                "IsAVC" => &data["IsAvc"],
                _ => continue,
            };
        }
        let text = match value {
            serde_json::Value::Bool(v) => if *v { t!("Yes") } else { t!("No") }.into(),
            serde_json::Value::String(v) if !v.trim().is_empty() => {
                if key == "Codec" {
                    v.to_uppercase()
                } else {
                    v.clone()
                }
            }
            serde_json::Value::Number(n) => match key {
                "Size" => t!(
                    "%{size} MiB",
                    size = number(n.as_f64().unwrap_or_default() / 1048576., 1)
                ),
                "Width" => {
                    if let Some(h) = data["Height"].as_u64() {
                        format!("{n}x{h}")
                    } else {
                        continue;
                    }
                }
                "Channels" => t!("%{count} ch", count = n),
                "BitRate" => t!("%{rate} kbps", rate = number(n.as_f64().unwrap_or_default() / 1000., 0)),
                "BitDepth" => t!("%{count} bit", count = n),
                "SampleRate" => t!("%{rate} Hz", rate = n),
                _ => n.to_string(),
            },
            _ => continue,
        };
        fields.push((t(label), text));
    }
    fields
}

pub(super) fn expand(client: &Client, items: Vec<Item>) -> Result<Vec<Item>, String> {
    let mut queue = titles_in(client, items)?;
    let mut seen = std::collections::HashSet::new();
    queue.retain(|item| item.location_type.as_deref() != Some("Virtual") && seen.insert(item.id.clone()));
    if queue.is_empty() {
        return Err(t!("No playable items").into());
    }
    Ok(queue)
}

fn titles_in(client: &Client, items: Vec<Item>) -> Result<Vec<Item>, String> {
    let mut queue = Vec::new();
    for item in items {
        let episodes = match item.kind.as_str() {
            "Playlist" => client.playlist_items(&item.id),
            "MusicAlbum" => client.album_tracks(&item.id),
            "MusicArtist" => client
                .items(&jfc_core::api::ItemsQuery {
                    artist_ids: vec![item.id.clone()],
                    types: vec!["Audio".into()],
                    recursive: true,
                    sort_by: vec![
                        "Album".into(),
                        "ParentIndexNumber".into(),
                        "IndexNumber".into(),
                        "SortName".into(),
                    ],
                    ..Default::default()
                })
                .map(|page| page.items),
            "PhotoAlbum" | "Folder" => client
                .items(&jfc_core::api::ItemsQuery {
                    parent_id: Some(item.id.clone()),
                    filters: vec!["IsNotFolder".into()],
                    recursive: true,
                    sort_by: vec!["SortName".into()],
                    ..Default::default()
                })
                .map(|page| page.items),
            "Series" => client.episodes(&item.id, None).map(|mut episodes| {
                // A show starts with its first season, and the server puts the specials before it.
                episodes.sort_by_key(|episode| episode.parent_index_number == Some(0));
                episodes
            }),
            "Season" => {
                let series = match item.series_id.as_ref() {
                    Some(id) => id.clone(),
                    None => client
                        .item(&item.id)
                        .map_err(|e| e.to_string())?
                        .series_id
                        .clone()
                        .ok_or(t!("Missing series ID"))?,
                };
                client.episodes(&series, Some(&item.id))
            }
            "BoxSet" => {
                let mut titles = browse::titles(client, &item.id).map_err(|e| e.to_string())?;
                titles.retain(|title| title.kind != "BoxSet");
                queue.extend(titles_in(client, titles)?);
                continue;
            }
            _ => {
                queue.push(item);
                continue;
            }
        }
        .map_err(|e| e.to_string())?;
        queue.extend(episodes);
    }
    Ok(queue)
}

/// Without characters that a file system does not take.
fn file_name(item: &Item, ext: &str) -> String {
    let label = if item.kind == "Episode" {
        format!(
            "{} S{:02}E{:02} - {}",
            item.series_name.as_deref().unwrap_or("Series"),
            item.parent_index_number.unwrap_or(0),
            item.index_number.unwrap_or(0),
            item.name
        )
    } else {
        item.name.clone()
    };
    let clean = |value: &str| {
        value
            .chars()
            .map(|ch| {
                if ch.is_control() || r#"<>:"/\|?*"#.contains(ch) {
                    '_'
                } else {
                    ch
                }
            })
            .collect::<String>()
    };
    // A name can have 255 bytes, and a character up to 4 of them.
    let stem = clean(&label)
        .char_indices()
        .take(90)
        .take_while(|(at, ch)| at + ch.len_utf8() <= 200)
        .map(|(_, ch)| ch)
        .collect::<String>();
    let id = clean(&item.id).chars().take(32).collect::<String>();
    format!("{} [{id}].{ext}", stem.trim())
}

/// Gives the file to Android, which loads it itself. False if it is there already or on its way.
#[cfg(target_os = "android")]
fn save_item(client: &Client, item: &Item, _: &Path, _: &AtomicBool) -> Result<bool, Box<dyn std::error::Error>> {
    // The first answer names the type of the file and its address, or says that the server refuses.
    let (url, ext, _) = client.download(item)?;
    let authorization = client.header_for(&url).unwrap_or_default();
    Ok(super::mobile::download(
        url.as_str(),
        &authorization,
        &file_name(item, &ext),
    )?)
}

/// False if the file is there already.
#[cfg(not(target_os = "android"))]
fn save_item(
    client: &Client,
    item: &Item,
    dir: &Path,
    cancel: &AtomicBool,
) -> Result<bool, Box<dyn std::error::Error>> {
    let (_, ext, mut body) = client.download(item)?;
    let dest = dir.join(file_name(item, &ext));
    if dest.exists() {
        return Ok(false);
    }
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    let mut buffer = vec![0; 128 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(t!("Download cancelled").into());
        }
        let n = body.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
    }
    if file.as_file().metadata().map_err(|e| e.to_string())?.len() == 0 {
        return Err(t!("Empty download").into());
    }
    file.persist_noclobber(dest).map_err(|e| e.to_string())?;
    Ok(true)
}

/// The titles that are gone, and what the user reads. After an error some can be gone, too. Only the server knows which,
/// and it says so when the page asks again.
fn deleted(ids: Vec<String>, result: jfc_core::api::Result<()>) -> (Vec<String>, String) {
    match result {
        Ok(()) => (ids, t!("Deleted").into()),
        Err(error) => (Vec::new(), error.to_string()),
    }
}

/// What the user reads after "Cancel download". Android goes on with the files that it has.
fn cancelled(saved: usize) -> String {
    if cfg!(target_os = "android") && saved > 0 {
        t!(
            "Download cancelled. Still in Android's downloads: %{count}",
            count = saved
        )
    } else {
        t!("Download cancelled").into()
    }
}

/// Whether the user can select a title, to do something with several at once.
pub(super) fn can_select(item: &Item) -> bool {
    matches!(item.kind.as_str(), "Movie" | "Series" | "Season" | "Episode")
}

/// Where a title is now that was at `n`. The server can send another order while a menu is open.
pub(super) fn find_again(items: &[Item], n: usize, is_it: impl Fn(&Item) -> bool) -> Option<usize> {
    if items.get(n).is_some_and(&is_it) {
        return Some(n);
    }
    items.iter().position(is_it)
}

impl Desktop {
    /// Where the title of a menu is now, on a card or as the title of the page. None if it is gone.
    pub(super) fn place_of(&self, id: &str, at: Option<(usize, usize)>) -> Option<Option<(usize, usize)>> {
        let Some((row, n)) = at else {
            return self.tv_opened().is_some_and(|item| item.id == id).then_some(None);
        };
        let n = find_again(&self.content.rows.get(row)?.1, n, |item| item.id == id)?;
        Some(Some((row, n)))
    }

    pub(super) fn media_item(&self, at: Option<(usize, usize)>) -> Option<&Item> {
        match at {
            Some((row, n)) => self.content.rows.get(row)?.1.get(n),
            None => self.tv_opened(),
        }
    }

    pub(super) fn toggle_item(&mut self, at: Option<(usize, usize)>, cx: &mut Context<Self>) {
        let Some(item) = self.media_item(at).cloned() else {
            return;
        };
        if let Some(i) = self.selected_items.iter().position(|v| v.id == item.id) {
            self.selected_items.remove(i);
        } else if can_select(&item) {
            self.selected_items.push(item);
            self.phone.is_choosing = false;
        }
        cx.notify();
    }

    /// What the menu of a title offers, on a card or on the page of the title.
    pub(super) fn media_actions(item: &Item, is_selected: bool, is_page: bool) -> Vec<(&'static str, IconName)> {
        let folder = matches!(item.kind.as_str(), "Season" | "Series" | "Playlist" | "MusicAlbum");
        let stream_info = matches!(item.kind.as_str(), "Movie" | "Episode");
        let playable =
            stream_info || folder || matches!(item.kind.as_str(), "Audio" | "Video" | "MusicVideo" | "Trailer");
        if is_page && !playable {
            let download = match item.kind.as_str() {
                "BoxSet" | "MusicArtist" => Some(texts!("Download All")),
                _ => (item.media_type == "Book").then_some(texts!("Download")),
            };
            return download.map(|label| (label, IconName::Download)).into_iter().collect();
        }
        let actions = [
            (if folder { texts!("Play All") } else { texts!("Play") }, IconName::Play),
            (texts!("Play all from here"), IconName::ListStart),
            (
                if is_selected {
                    texts!("Deselect")
                } else {
                    texts!("Select")
                },
                IconName::SquareCheck,
            ),
            (texts!("Add to playlist"), IconName::ListPlus),
            (
                if folder {
                    texts!("Download All")
                } else {
                    texts!("Download")
                },
                IconName::Download,
            ),
            (texts!("Copy Stream URL"), IconName::Copy),
            (texts!("Media Info"), IconName::Info),
        ];
        let is_offered = |label: &str| match label {
            "Copy Stream URL" => !folder,
            "Media Info" => stream_info,
            "Select" | "Deselect" => can_select(item),
            "Play all from here" => !is_page || item.kind == "Episode",
            _ => true,
        };
        actions.into_iter().filter(|(label, _)| is_offered(label)).collect()
    }

    /// What of `actions` the account, the device and the downloads can do. Some of them need the server.
    pub(super) fn available(
        &self,
        item: &Item,
        mut actions: Vec<(&'static str, IconName)>,
    ) -> Vec<(&'static str, IconName)> {
        const HERE: [&str; 4] = ["Play", "Play All", "Play all from here", "Media Info"];
        actions.retain(|(label, _)| match *label {
            label if self.is_away() => HERE.contains(&label),
            "Download" | "Download All" => self.may_download(item) || self.may_save(),
            _ => true,
        });
        actions
    }

    /// Whether files can go into a folder of the user.
    pub(super) fn may_save(&self) -> bool {
        can_download() && self.policy.enable_content_downloading
    }

    /// Runs an entry of `media_actions`.
    pub(super) fn run_action(
        &mut self,
        label: &'static str,
        at: Option<(usize, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(label, "Select" | "Deselect") {
            self.toggle_item(at, cx);
            return;
        }
        let Some(item) = self.media_item(at).cloned() else {
            return;
        };
        let items = if let Some((row, n)) = at
            && label == "Play all from here"
        {
            self.content.rows[row].1[n..].to_vec()
        } else {
            vec![item]
        };
        self.media_action(label, items, at.is_none(), window, cx);
    }

    pub(super) fn media_menu(
        mut menu: PopupMenu,
        app: WeakEntity<Self>,
        id: &str,
        at: Option<(usize, usize)>,
        actions: &[(&'static str, IconName)],
    ) -> PopupMenu {
        for &(label, icon) in actions {
            if matches!(label, "Select" | "Deselect" | "Media Info") {
                menu = menu.separator();
            }
            let (app, id) = (app.clone(), id.to_owned());
            menu = menu.item(PopupMenuItem::new(t(label)).icon(icon).on_click(move |_, window, cx| {
                let _ = app.update(cx, |app, cx| {
                    if let Some(at) = app.place_of(&id, at) {
                        app.run_action(label, at, window, cx);
                    }
                });
            }));
        }
        menu
    }

    pub(super) fn media_action(
        &mut self,
        label: &'static str,
        items: Vec<Item>,
        details: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else { return };
        let Some(first) = items.first() else { return };
        if self.manage_action(label, &items, cx) {
            return;
        }
        let profile = self.cache_dir.clone();
        let id = first.id.clone();
        if label == "Copy Stream URL" {
            let folder = if first.media_type == "Audio" { "Audio" } else { "Videos" };
            if let Ok(mut url) = client.resolve(&format!("{folder}/{id}/stream")) {
                url.query_pairs_mut().append_pair("static", "true");
                if details && let Some(source) = &self.selected_source {
                    url.query_pairs_mut().append_pair("mediaSourceId", source);
                }
                cx.write_to_clipboard(ClipboardItem::new_string(url.into()));
                self.tell(t!("Stream URL copied. Sign-in required."));
                cx.notify();
            }
            return;
        }
        if matches!(label, "Download" | "Download All") && items.iter().all(|item| self.may_download(item)) {
            let source = self.selected_source.clone().filter(|_| details);
            return self.ask_what_to_download(items, source, cx);
        }
        if matches!(label, "Download" | "Download All" | "Save as files") {
            if self.download.is_some() {
                self.notice = t!("A download is already running").into();
                cx.notify();
                return;
            }
            // Android has one public folder for it and nothing to choose.
            let picker = (!cfg!(target_os = "android")).then(|| {
                cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some(t!("Download here").into()),
                })
            });
            cx.spawn(async move |this, cx| {
                let picked = match picker {
                    Some(picker) => picker.await,
                    None => Ok(Ok(Some(vec![PathBuf::new()]))),
                };
                let mut paths = match picked {
                    Ok(Ok(Some(paths))) => paths,
                    Ok(Ok(None)) => return,
                    _ => {
                        let _ = this.update(cx, |app, cx| {
                            app.notice = t!("Could not open the folder picker").into();
                            cx.notify();
                        });
                        return;
                    }
                };
                let Some(dir) = paths.pop() else { return };
                let cancel = Arc::new(AtomicBool::new(false));
                if !this
                    .update(cx, |app, cx| {
                        if app.client.is_none() || !Arc::ptr_eq(&app.cache_dir, &profile) || app.download.is_some() {
                            return false;
                        }
                        app.download = Some(Download {
                            progress: t!("Preparing downloads...").into(),
                            cancel: cancel.clone(),
                        });
                        app.selected_items.clear();
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    return;
                }
                let (tx, rx) = flume::unbounded();
                let task = cx.background_spawn(async move {
                    let queue = expand(&client, items)?;
                    let mut saved = 0;
                    let mut skipped = 0;
                    let mut errors = Vec::new();
                    let mut unreachable = None;
                    for (n, item) in queue.iter().enumerate() {
                        if cancel.load(Ordering::Relaxed) {
                            return Err(cancelled(saved));
                        }
                        let progress = t!(
                            "Downloading %{number} of %{count} · %{title}",
                            number = n + 1,
                            count = queue.len(),
                            title = item.name
                        );
                        let _ = tx.send(progress);
                        match save_item(&client, item, &dir, &cancel) {
                            Ok(true) => saved += 1,
                            Ok(false) => skipped += 1,
                            Err(_) if cancel.load(Ordering::Relaxed) => return Err(cancelled(saved)),
                            // The others would fail, too. Android takes the network from an app that the user has left.
                            Err(e) if matches!(e.downcast_ref(), Some(jfc_core::api::Error::Unreachable { .. })) => {
                                unreachable = Some(e);
                                break;
                            }
                            Err(e) => errors.push(format!("{}: {e}", item.name)),
                        }
                    }
                    let saved = if unreachable.is_some() {
                        t!("%{number} of %{count}", number = saved, count = queue.len())
                    } else {
                        saved.to_string()
                    };
                    let mut summary = if cfg!(target_os = "android") {
                        t!(
                            "Saving %{saved} to Downloads, %{skipped} already saved or waiting",
                            saved = saved,
                            skipped = skipped
                        )
                    } else {
                        t!(
                            "%{saved} downloaded · %{skipped} already saved",
                            saved = saved,
                            skipped = skipped
                        )
                    };
                    if let Some(first) = errors.first() {
                        let failed = t!("%{count} failed", count = errors.len());
                        summary.push_str(&format!(" · {failed} · {first}"));
                    }
                    let is_whole = errors.is_empty() && unreachable.is_none();
                    if let Some(e) = unreachable {
                        summary.insert_str(0, &format!("{e} "));
                    }
                    Ok((summary, is_whole))
                });
                while let Ok(progress) = rx.recv_async().await {
                    let _ = this.update(cx, |app, cx| {
                        if Arc::ptr_eq(&app.cache_dir, &profile)
                            && let Some(download) = &mut app.download
                        {
                            download.progress = progress;
                            cx.notify();
                        }
                    });
                }
                let (message, is_whole) = task.await.unwrap_or_else(|e| (e, false));
                let _ = this.update(cx, |app, cx| {
                    if app.client.is_some() && Arc::ptr_eq(&app.cache_dir, &profile) {
                        app.download = None;
                        if is_whole {
                            app.tell(message);
                        } else {
                            app.notice = message;
                        }
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }
        let mut options = PlayOptions::default();
        if details && !first.is_folder && !matches!(label, "Instant Mix" | "Trailer") {
            options.media_source_id = self.selected_source.clone();
            options.audio_stream_index = self.selected_audio;
            options.subtitle_stream_index = self.selected_subtitle;
        }
        if label == "Play"
            && items.len() == 1
            && !matches!(first.kind.as_str(), "Season" | "Series" | "Playlist" | "MusicAlbum")
        {
            self.play_queue(items, options, window, cx);
            return;
        }
        let library = match &self.page {
            Page::Library(id, _, options) if matches!(label, "Play library" | "Slideshow") => {
                Some((id.clone(), options.clone()))
            }
            _ => None,
        };
        let generation = self.generation.clone();
        let start = generation.load(Ordering::Relaxed);
        let waits = self.tv_wait_for(label, cx);
        let offline = self.away_store();
        let task = cx.background_spawn(async move {
            if let Some(offline) = &offline {
                return offline::queue(offline, label, items, details).ok_or_else(|| t(offline::NOT_HERE).to_owned());
            }
            match label {
                "Instant Mix" => {
                    let mix = client.instant_mix(&id, 50).map_err(|e| e.to_string())?;
                    if mix.is_empty() {
                        return Err(t!("No matching tracks").into());
                    }
                    Ok(Dialog::Queue(mix))
                }
                // The next episode of a show, or all of them if every one was watched.
                "Resume" => match tv::next_episode(&client, &items[0]).map_err(|e| e.to_string())? {
                    Some(next) => Ok(Dialog::Queue(vec![next])),
                    None => expand(&client, items).map(Dialog::Queue),
                },
                "Trailer" => match client.local_trailers(&id) {
                    Ok(trailers) if trailers.is_empty() => Err(t!("No trailer").into()),
                    trailers => trailers.map(Dialog::Queue).map_err(|e| e.to_string()),
                },
                "Media Info" => client
                    .item(&id)
                    .map(Box::new)
                    .map(Dialog::Info)
                    .map_err(|e| e.to_string()),
                "Add to playlist" => {
                    let ids = expand(&client, items)?.into_iter().map(|i| i.id.clone()).collect();
                    client
                        .playlists()
                        .map(|lists| Dialog::Lists("playlist", ids, lists))
                        .map_err(|e| e.to_string())
                }
                "Add to collection" => client
                    .collections(&jfc_core::api::ItemsQuery {
                        sort_by: vec!["SortName".into()],
                        ..Default::default()
                    })
                    .map(|page| {
                        Dialog::Lists(
                            "collection",
                            items.into_iter().map(|i| i.id.clone()).collect(),
                            page.items,
                        )
                    })
                    .map_err(|e| e.to_string()),
                _ => {
                    let mut items = items;
                    if let Some((parent, options)) = library {
                        items.clear();
                        loop {
                            if generation.load(Ordering::Relaxed) != start {
                                return Err(t!("Library changed").into());
                            }
                            let page = client
                                .page(
                                    options.path(),
                                    &options.query_with_albums(&parent, items.len(), label == "Slideshow"),
                                )
                                .map_err(|e| e.to_string())?;
                            if page.items.is_empty() {
                                break;
                            }
                            items.extend(page.items);
                            if items.len() >= page.total_record_count as usize {
                                break;
                            }
                        }
                    } else if details
                        && label == "Play all from here"
                        && let Some(series) = items[0].series_id.as_deref()
                    {
                        let episodes = client
                            .episodes(series, items[0].season_id.as_deref())
                            .map_err(|e| e.to_string())?;
                        if let Some(index) = episodes.iter().position(|e| e.id == id) {
                            items = episodes.into_iter().skip(index).collect();
                        }
                    }
                    Ok(Dialog::Queue(expand(&client, items)?))
                }
            }
        });
        let page = self.page.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                if app.page != page || app.client.is_none() || !Arc::ptr_eq(&profile, &app.cache_dir) {
                    return;
                }
                if !waits.is_none_or(|waits| app.tv_takes(waits, result.is_err())) {
                    return;
                }
                match result {
                    Ok(Dialog::Queue(items)) if items[0].kind == "Photo" || label == "Slideshow" => {
                        match items
                            .iter()
                            .find(|item| item.kind == "Photo")
                            .map(|item| item.id.clone())
                        {
                            Some(id) => app.open_photos(items, &id, true, window, cx),
                            None => app.notice = t!("There are no photos here").into(),
                        }
                    }
                    Ok(Dialog::Queue(mut items)) => {
                        items.retain(|item| item.kind != "Photo");
                        if label == "Resume" {
                            let playback = &app.store.get().playback;
                            options.start = playback.resume_from(items[0].resume_position());
                        }
                        app.play_queue(items, options, window, cx);
                    }
                    Ok(dialog) => app.show_dialog(dialog, cx),
                    Err(e) => app.notice = e,
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn media_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        // A TV has a list for the selection.
        let has_selected = !self.selected_items.is_empty() && !is_tv();
        if self.download.is_none() && !has_selected {
            return None;
        }
        let mut bar = div()
            .px_5()
            .when(is_tv(), |d| d.px(px(TV_SIDE)))
            .py_2()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .bg(panel(0x202124));
        if let Some(job) = &self.download {
            let cancel = job.cancel.clone();
            bar = bar
                .child(div().min_w_0().flex_1().truncate().child(job.progress.clone()))
                .child(
                    button("stop-download", t!("Cancel download"))
                        .on_click(move |_, _, _| cancel.store(true, Ordering::Relaxed)),
                );
        }
        if has_selected {
            bar = bar.child(t!("%{count} selected", count = self.selected_items.len()));
            for label in [texts!("Play"), texts!("Add to playlist"), texts!("Download")]
                .into_iter()
                .filter(|label| *label != "Download" || !self.is_away() && self.may_save())
                .chain(
                    self.manage_actions(&self.selected_items, false)
                        .into_iter()
                        .map(|a| a.0),
                )
                .chain([texts!("Clear")])
            {
                bar = bar.child(button(format!("batch-{label}"), t(label)).on_click(cx.listener(
                    move |app, _, window, cx| {
                        if label == "Clear" {
                            app.selected_items.clear();
                            cx.notify();
                        } else {
                            app.media_action(label, app.selected_items.clone(), false, window, cx);
                        }
                    },
                )));
            }
        }
        Some(bar)
    }

    /// Shows a dialog, on a TV as a list at the side if there is one for it.
    pub(super) fn show_dialog(&mut self, dialog: Dialog, cx: &mut Context<Self>) {
        self.media_dialog = self.tv_show_dialog(dialog, cx);
    }

    /// Puts titles into a playlist or a collection. Without an id a new one gets this name.
    pub(super) fn add_to_list(
        &mut self,
        kind: &'static str,
        id: Option<String>,
        name: String,
        ids: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.run_task(
            cx,
            move |client| match (kind, id) {
                ("playlist", Some(id)) => client.add_to_playlist(&id, &ids),
                ("playlist", None) => client.create_playlist(&name, &ids).map(drop),
                (_, Some(id)) => client.change_collection(&id, &ids, true),
                (_, None) => client.create_collection(&name, &ids),
            },
            move |app, (), _| {
                app.tell(match kind {
                    "playlist" => t!("Added to playlist"),
                    _ => t!("Added to collection"),
                });
                app.selected_items.clear();
            },
        );
    }

    pub(super) fn delete_items(&mut self, items: Vec<Item>, cx: &mut Context<Self>) {
        let ids = items.into_iter().map(|i| i.id.clone()).collect::<Vec<_>>();
        let page = self.page.clone();
        self.run_task(
            cx,
            move |client| {
                let result = client.delete_items(&ids);
                Ok(deleted(ids, result))
            },
            move |app, (deleted, message), cx| {
                let gone = |page: &Page| matches!(page, Page::Details(id) if deleted.contains(id));
                app.history.retain(|visited| !gone(&visited.page));
                app.phone.forget(gone);
                let visited = app.history.iter_mut().chain(app.phone.visited());
                let views = visited.filter_map(|visited| visited.view.as_mut());
                views.for_each(|view| view.content.remove(&deleted));
                app.change_rows(|content| content.remove(&deleted));
                app.forget_photos(&deleted, cx);
                if gone(&app.page) {
                    app.back(cx);
                } else if app.page == page {
                    app.refresh_behind(cx);
                }
                if deleted.is_empty() {
                    app.notice = message;
                } else {
                    app.tell(message);
                }
            },
        );
    }

    /// Closes the dialog that is on top, if there is one.
    pub(super) fn close_dialog(&mut self) -> bool {
        if !self.plugins.has_dialog() && self.phone_close_sheet() {
            return true;
        }
        // On a page of a TV the one of a plugin is a list at the side, which has keys of its own.
        let is_list = is_tv() && !self.tv_is_covered();
        if self.plugins.has_dialog() && !is_list {
            self.plugins.close_dialog(None);
            return true;
        }
        self.media_dialog.take().is_some()
    }

    /// Asks before it does something that takes work to undo.
    pub(super) fn ask(&mut self, question: tv::Question) {
        self.media_dialog = Some(Dialog::Ask(question));
        self.tv_aim_again();
    }

    /// Adds the titles of the open dialog to a playlist or a collection, or makes a new one with this name.
    pub(super) fn add_to_open_list(&mut self, id: Option<String>, name: String, cx: &mut Context<Self>) {
        if id.is_none() && name.is_empty() {
            return;
        }
        if let Some(Dialog::Lists(kind, ids, _)) = self.media_dialog.take() {
            self.add_to_list(kind, id, name, ids, cx);
        }
    }

    /// Deletes the titles that the open dialog asks about.
    pub(super) fn delete_chosen(&mut self, cx: &mut Context<Self>) {
        if let Some(Dialog::Delete(items)) = self.media_dialog.take() {
            self.delete_items(items, cx);
        }
    }

    /// The dialog that is open, over the page.
    pub(super) fn media_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.is_on_phone() {
            return self.phone_overlay(window, cx);
        }
        let panel = Part::Dialog
            .dress(div().rounded_lg().bg(panel(0x222326)))
            .id("media-dialog")
            .w(rems(32.))
            .max_w_full()
            .max_h(relative(0.8))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .p_5();
        let panel = self.media_panel(panel, window, cx)?;
        let overlay = div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000099))
            .child(panel);
        Some(overlay.into_any_element())
    }

    /// Puts everything that the open dialog has into the `panel`.
    pub(super) fn media_panel(
        &self,
        mut panel: Stateful<Div>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let is_asking = matches!(self.media_dialog, Some(Dialog::Delete(_) | Dialog::Ask(_)));
        let mut close = None;
        match self.media_dialog.as_ref()? {
            Dialog::Filters(options, current) => {
                panel = panel.child(headed(Part::DialogHeading, div().text_xl(), t!("Library filters")));
                let kind = match &self.page {
                    Page::Library(_, _, options) => options.item_kind(),
                    _ => None,
                };
                for (index, (label, _)) in browse::FACETS.into_iter().enumerate() {
                    let choices = filter_choices(index, options, kind);
                    if choices.len() == 1 {
                        continue;
                    }
                    panel = panel.child(
                        Self::media_selector(
                            t(label),
                            choices,
                            current[index].clone(),
                            move |app, value| {
                                if let Some(Dialog::Filters(_, selected)) = &mut app.media_dialog {
                                    selected[index] = value;
                                }
                            },
                            cx,
                        )
                        .justify_between(),
                    );
                }
                panel = panel.child(
                    div()
                        .flex()
                        .gap_2()
                        .children([texts!("Apply"), texts!("Clear filters")].map(|label| {
                            button(label, t(label)).on_click(cx.listener(move |app, _, _, cx| {
                                if let Some(Dialog::Filters(_, selected)) = app.media_dialog.take() {
                                    app.change_view(cx, |options| {
                                        if label == "Apply" {
                                            options.facets = selected;
                                        } else {
                                            *options.facets = Default::default();
                                            options.filter = 0;
                                        }
                                    });
                                }
                            }))
                        })),
                );
            }
            Dialog::Info(item) => {
                panel = panel
                    .w(rems(68.))
                    .child(headed(Part::DialogHeading, div().text_xl(), t!("Media Info")))
                    .child(item.name.clone());
                let sources = item.raw["MediaSources"]
                    .as_array()
                    .filter(|s| !s.is_empty())
                    .map_or_else(|| std::slice::from_ref(item.raw.as_ref()), Vec::as_slice);
                let mut index = 0usize;
                for source in sources {
                    let mut header = div().flex().flex_wrap().items_center().gap_3().flex_shrink_0();
                    if sources.len() > 1
                        && let Some(name) = source["Name"].as_str()
                    {
                        header = header.child(name.to_owned());
                    }
                    for (label, value) in media_fields(source) {
                        header = header.child(div().text_sm().child(format!("{label}  {value}")));
                    }
                    panel = panel.child(header);
                    let mut columns = div().flex().flex_wrap().items_start().gap_4().flex_shrink_0();
                    let streams = source["MediaStreams"]
                        .as_array()
                        .filter(|v| !v.is_empty())
                        .or_else(|| item.raw["MediaStreams"].as_array().filter(|_| sources.len() == 1));
                    for stream in streams.into_iter().flatten() {
                        let title = stream["Type"]
                            .as_str()
                            .map_or_else(|| t!("Stream").to_owned(), language::server_word);
                        let fields = media_fields(stream);
                        let mut copy = title.clone();
                        let mut rows = div().text_sm();
                        for (label, value) in fields {
                            copy.push_str(&format!("\n{label}: {value}"));
                            rows = rows.child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .py_0p5()
                                    .child(div().w(rems(7.)).flex_shrink_0().opacity(faint(0.72)).child(label))
                                    .child(div().flex_1().min_w_0().child(value)),
                            );
                        }
                        let heading = div().flex().items_center().gap_2().mb_2().text_lg().child(title).child(
                            div()
                                .id(("copy-stream", index))
                                .size_8()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(|d| d.bg(veil(0xffffff22)))
                                .child(Icon::new(IconName::Copy).size_4())
                                .tooltip(|w, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(t!("Copy stream info")).build(w, cx)
                                })
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                                }),
                        );
                        columns = columns.child(div().w(rems(20.)).max_w_full().child(heading).child(rows));
                        index += 1;
                    }
                    panel = panel.child(columns);
                }
                if index == 0 {
                    panel = panel.child(t!("No stream details available"));
                }
            }
            &Dialog::Lists(kind, _, ref lists) => {
                let [new, add, create] = match kind {
                    "playlist" => [t!("New playlist name"), t!("Add to playlist"), t!("Create playlist")],
                    _ => [
                        t!("New collection name"),
                        t!("Add to collection"),
                        t!("Create collection"),
                    ],
                };
                let input = window.use_keyed_state("list-name", cx, |window, cx| {
                    InputState::new(window, cx).placeholder(new)
                });
                panel = panel
                    .child(headed(Part::DialogHeading, div().text_xl(), add))
                    .child(Part::Field.on(Input::new(&input)));
                for (n, list) in std::iter::once(None).chain(lists.iter().map(Some)).enumerate() {
                    let input = input.clone();
                    let id = list.map(|v| v.id.clone());
                    panel = panel.child(
                        button(("list", n), list.map_or_else(|| create.to_owned(), |v| v.name.clone()))
                            .flex_shrink_0()
                            .on_click(cx.listener(move |app, _, _, cx| {
                                let name = input.read(cx).value().trim().to_owned();
                                app.add_to_open_list(id.clone(), name, cx);
                            })),
                    );
                }
            }
            Dialog::Delete(items) => {
                let question = match items.as_slice() {
                    [item] => t!("Delete %{title}?", title = item.name),
                    items => plural!("Delete %{count} item?", "Delete %{count} items?", count = items.len()),
                };
                panel = panel.child(headed(Part::DialogHeading, div().text_xl(), question));
                if items.iter().any(|i| !matches!(i.kind.as_str(), "BoxSet" | "Playlist")) {
                    panel = panel.child(t!("The files on the server are deleted too."));
                }
                panel = panel.child(
                    delete_button("delete-items", t!("Delete"))
                        .flex_shrink_0()
                        .on_click(cx.listener(|app, _, _, cx| app.delete_chosen(cx))),
                );
            }
            Dialog::Download(wanted) => panel = self.download_dialog(wanted, panel, window, cx),
            Dialog::Ask(tv::Question::SignOutWith) => panel = self.sign_out_dialog(panel, window, cx),
            &Dialog::Ask(question) => {
                let [title, no, yes] = question.words();
                close = Some(no);
                panel = panel.child(headed(Part::DialogHeading, div().text_xl(), title)).child(
                    delete_button("agree", yes)
                        .flex_shrink_0()
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.media_dialog = None;
                            question.agree(app, window, cx);
                            cx.notify();
                        })),
                );
            }
            Dialog::Devices(devices) => {
                panel = panel.child(headed(Part::DialogHeading, div().text_xl(), t!("Play on")));
                if devices.is_empty() {
                    panel = panel.child(t!("No other devices"));
                }
                let current = self.target.as_ref().map(|t| t.id.as_str());
                for (n, device) in std::iter::once(None)
                    .filter(|_| current.is_some())
                    .chain(devices.iter().map(Some))
                    .enumerate()
                {
                    let label = device.map_or_else(
                        || t!("This device").to_owned(),
                        |device| {
                            ["DeviceName", "Client", "UserName"]
                                .iter()
                                .filter_map(|key| device[key].as_str())
                                .collect::<Vec<_>>()
                                .join(" · ")
                        },
                    );
                    let active = device.is_some_and(|device| device["Id"].as_str() == current);
                    let device = device.cloned();
                    panel = panel.child(
                        button(("device", n), label)
                            .flex_shrink_0()
                            .when(active, |d| accented(d, 0x007da5))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.media_dialog = None;
                                match &device {
                                    Some(device) => app.play_on(device, cx),
                                    None => app.target = None,
                                }
                                cx.notify();
                            })),
                    );
                }
            }
            Dialog::Refresh(refresh) => panel = self.refresh_panel(panel, refresh, cx),
            Dialog::Identify(identify) => panel = self.identify_panel(panel, identify, window, cx),
            Dialog::Queue(_) => return None,
        }
        panel = panel.child(
            button("close-media", close.unwrap_or(t!("Close")))
                .flex_shrink_0()
                .when(is_asking, |d| d.child(self.tv_start_here(true)))
                .when(close.is_some(), |d| accented(d, 0x007da5))
                .on_click(cx.listener(|app, _, _, cx| {
                    app.media_dialog = None;
                    cx.notify();
                })),
        );
        Some(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::{AtomicBool, Client, Desktop, Item, deleted, expand, save_item};
    use std::io::{BufRead, BufReader, Write};

    #[test]
    fn after_an_error_the_page_asks_which_titles_are_gone() {
        let ids = vec!["a".to_owned(), "b".to_owned()];
        assert_eq!(deleted(ids.clone(), Ok(())), (ids.clone(), "Deleted".to_owned()));
        let (gone, message) = deleted(ids, Err(jfc_core::api::Error::NotFound));
        assert_eq!((gone.len(), message), (0, jfc_core::api::Error::NotFound.to_string()));
    }

    #[test]
    fn a_title_offers_only_what_it_can_do() {
        let names = |kind: &str, media: &str, is_page| {
            let item = serde_json::json!({"Type": kind, "MediaType": media});
            let actions = Desktop::media_actions(&serde_json::from_value(item).unwrap(), false, is_page);
            actions.into_iter().map(|(name, _)| name).collect::<Vec<_>>()
        };
        let film = [
            "Play",
            "Select",
            "Add to playlist",
            "Download",
            "Copy Stream URL",
            "Media Info",
        ];
        assert_eq!(names("Movie", "Video", true), film);
        let list = ["Play All", "Select", "Add to playlist", "Download All"];
        for kind in ["Series", "Season"] {
            assert_eq!(names(kind, "", true), list);
        }
        let list = ["Play All", "Add to playlist", "Download All"];
        for kind in ["Playlist", "MusicAlbum"] {
            assert_eq!(names(kind, "", true), list);
        }
        assert_eq!(names("Episode", "Video", true)[1], "Play all from here");
        assert_eq!(names("Movie", "Video", false)[1], "Play all from here");
        assert_eq!(names("Book", "Book", true), ["Download"]);
        for kind in ["BoxSet", "MusicArtist"] {
            assert_eq!(names(kind, "", true), ["Download All"]);
        }
        assert!(names("Person", "", true).is_empty());
    }

    #[test]
    fn a_menu_finds_its_title_again() {
        let items = |ids: &str| {
            let item = |id: char| serde_json::from_value(serde_json::json!({"Id": id})).unwrap();
            ids.chars().map(item).collect::<Vec<super::Item>>()
        };
        let find = |ids: &str, n| super::find_again(&items(ids), n, |item| item.id == "b");
        assert_eq!(find("abc", 1), Some(1));
        assert_eq!(find("bac", 1), Some(0));
        assert_eq!(find("ac", 1), None);
        // The same title twice in a playlist.
        assert_eq!(find("bab", 2), Some(2));
    }

    #[test]
    fn a_file_is_named_after_its_title() {
        let episode = serde_json::json!({
            "Id": "e1", "Type": "Episode", "Name": "Who?", "SeriesName": "50% Off", "ParentIndexNumber": 1, "IndexNumber": 2,
        });
        let episode = serde_json::from_value(episode).unwrap();
        assert_eq!(super::file_name(&episode, "mkv"), "50% Off S01E02 - Who_ [e1].mkv");
        let film = serde_json::from_value(serde_json::json!({"Id": "f1", "Type": "Movie", "Name": "A/B"})).unwrap();
        assert_eq!(super::file_name(&film, "mp4"), "A_B [f1].mp4");
        let long = serde_json::json!({"Id": "0".repeat(32), "Type": "Movie", "Name": "\u{6620}".repeat(90)});
        let name = super::file_name(&serde_json::from_value(long).unwrap(), "webm");
        assert!(name.len() <= 255 && name.starts_with(&"\u{6620}".repeat(66)));
    }

    #[test]
    fn stream_fields_preserve_false_and_exclude_paths() {
        let fields = super::media_fields(&serde_json::json!({"IsAVC"
:false,"BitDepth":10,"Width":1920,"Height":1080,"BitRate":1001000,"Path":"private","AverageFrameRate":23.976025}));
        assert_eq!(
            fields,
            [
                ("AVC", "No".into()),
                ("Resolution", "1920x1080".into()),
                ("Framerate", "23.976025".into()),
                ("Bitrate", "1001 kbps".into()),
                ("Bit depth", "10 bit".into())
            ]
        );
    }

    #[test]
    fn a_show_starts_with_its_first_season() {
        let client = crate::browse::tests::serve(|request, _| {
            let episodes = r#"{"Id":"s","ParentIndexNumber":0},{"Id":"a","ParentIndexNumber":1},{"Id":"between","ParentIndexNumber":0},{"Id":"b","ParentIndexNumber":2}"#;
            assert!(request.contains("/Shows/show/Episodes"));
            ("200 OK", format!(r#"{{"Items":[{episodes}]}}"#))
        });
        let queue = |item: serde_json::Value| {
            let queue = expand(&client, vec![serde_json::from_value(item).unwrap()]).unwrap();
            queue.iter().map(|item| item.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(
            queue(serde_json::json!({"Type": "Series", "Id": "show"})),
            ["a", "b", "s", "between"]
        );
        // A season keeps the order of the server.
        let season = serde_json::json!({"Type": "Season", "Id": "s1", "SeriesId": "show"});
        assert_eq!(queue(season), ["s", "a", "between", "b"]);
    }

    #[test]
    fn collections_play_their_titles() {
        let client = crate::browse::tests::serve(|request, _| {
            let items = match request {
                request if request.contains("parentId=films") => {
                    r#"{"Id":"a","Type":"Movie"},{"Id":"b","Type":"Movie"}"#
                }
                request if request.contains("parentId=mixed") => {
                    r#"{"Id":"b","Type":"Movie"},{"Id":"show","Type":"Series"},{"Id":"films","Type":"BoxSet"}"#
                }
                // A show without files, and one that has some.
                request if request.contains("parentId=planned") => r#"{"Id":"later","Type":"Series"}"#,
                request if request.contains("/Shows/later/Episodes") => r#"{"Id":"x","LocationType":"Virtual"}"#,
                request if request.contains("/Shows/show/Episodes") => r#"{"Id":"e","Type":"Episode"}"#,
                _ => "",
            };
            ("200 OK", format!(r#"{{"Items":[{items}]}}"#))
        });
        let collection = |id| serde_json::json!({"Id": id, "Type": "BoxSet"});
        let items = ["films", "empty", "planned", "mixed"].map(collection).to_vec();
        let queue = expand(&client, serde_json::from_value(items.into()).unwrap()).unwrap();
        assert_eq!(queue.iter().map(|item| &*item.id).collect::<Vec<_>>(), ["a", "b", "e"]);
    }

    #[test]
    fn downloads_expand_seasons_and_series_without_overwriting_files() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = Client::new(&format!("http://{}", listener.local_addr().unwrap()), "test").unwrap();
        client.set_session(Some(jfc_core::api::Session {
            user_id: "u".into(),
            user_name: "test".into(),
            token: "test".into(),
        }));
        let server = std::thread::spawn(move || {
            for i in 0..6 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut lines = BufReader::new(&stream).lines();
                let request = lines.next().unwrap().unwrap();
                while !lines.next().unwrap().unwrap().is_empty() {}
                let body = if i < 2 {
                    assert!(request.starts_with("GET /Shows/show/Episodes?"));
                    assert_eq!(request.contains("seasonId=s2"), i == 1);
                    r#"{"Items":[{"Id":"e","Name":"../Title","Type":"Episode","SeriesName":"Show","ParentIndexNumber":2,"IndexNumber":1},{"Id":"missing","LocationType":"Virtual"}]}"#
                } else {
                    assert!(request.starts_with("GET /Items/e/Download "));
                    "movie"
                };
                let length = body.len() + usize::from(i == 5);
                write!(stream,"HTTP/1.1 200 OK\r\nContent-Disposition: attachment; filename=movie.mkv\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}").unwrap();
            }
        });
        let items: Vec<Item> = serde_json::from_str(r#"[{"Type":"Series","Id":"show"},{"Type":"Season","Id":"s2","SeriesId":"show"},{"Type":"Episode","Id":"e"}]"#).unwrap();
        let episodes = expand(&client, items).unwrap();
        assert_eq!(episodes.len(), 1);
        let item = &episodes[0];
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        assert!(save_item(&client, item, dir.path(), &cancel).unwrap());
        let file = dir.path().join("Show S02E01 - .._Title [e].mkv");
        assert_eq!(std::fs::read(&file).unwrap(), b"movie");
        std::fs::write(&file, b"keep").unwrap();
        assert!(!save_item(&client, item, dir.path(), &cancel).unwrap());
        assert_eq!(std::fs::read(&file).unwrap(), b"keep");
        let scratch = tempfile::tempdir().unwrap();
        assert!(save_item(&client, item, scratch.path(), &AtomicBool::new(true)).is_err());
        assert!(save_item(&client, item, scratch.path(), &cancel).is_err());
        assert_eq!(std::fs::read_dir(scratch.path()).unwrap().count(), 0);
        server.join().unwrap();
    }
}
