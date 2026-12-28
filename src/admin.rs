use super::*;
use gpui_kit::component::{
    Disableable,
    button::Button,
    checkbox::Checkbox,
    input::{Input, Textarea, TextareaState},
    popover::Popover,
    progress::Progress,
};
use jfc_core::api::AdminEditor;
use serde_json::Value;
use ui::button;

const SECTIONS: &[&str] = &[
    "Overview",
    "Sessions",
    "Users",
    "Libraries",
    "Scheduled Tasks",
    "Server Plugins",
    "Plugin Catalog",
    "Server Themes",
    "Devices",
    "Activity",
    "Logs",
    "General",
    "Networking",
    "Display",
    "Metadata",
    "NFO",
    "Resume",
    "Streaming",
    "Transcoding",
    "Trickplay",
    "Recording settings",
    "Backups",
    "API Keys",
    "Repositories",
    "Live TV settings",
];

/// A time in minutes after midnight. The end of the day stays 24:00, which no clock shows.
pub(super) fn time_of_day(minutes: i64, clock: &str) -> String {
    let time = jiff::civil::Time::new((minutes / 60) as i8, (minutes % 60) as i8, 0, 0);
    time.map_or("24:00".into(), |time| time.strftime(clock).to_string())
}

impl Desktop {
    pub(super) fn library_scan(&mut self, start: bool, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        if self.scanning {
            return;
        }
        self.scanning = start;
        self.scan_task = Some(cx.spawn(async move |this, cx| {
            let mut pending = start;
            let mut retries = if start { 5 } else { 0 };
            loop {
                let client = client.clone();
                let result = cx
                    .background_spawn(async move {
                        if pending {
                            client.admin_action("Scan libraries", "", "")?;
                        }
                        client.request("GET", "ScheduledTasks", &[], None)
                    })
                    .await;
                pending = false;
                let task = result
                    .as_ref()
                    .ok()
                    .and_then(Value::as_array)
                    .and_then(|tasks| tasks.iter().find(|task| task["Key"] == "RefreshLibrary"));
                let running = task.is_some_and(|task| matches!(task["State"].as_str(), Some("Running" | "Cancelling")));
                if running {
                    retries = 0;
                } else if retries > 0 && result.is_ok() {
                    retries -= 1;
                } else {
                    let _ = this.update(cx, |app, cx| {
                        app.scan_task = None;
                        app.scanning = false;
                        app.scan_progress = None;
                        if let Err(error) = &result
                            && start
                        {
                            app.notice = error.to_string();
                        } else if task.is_none() && start {
                            app.notice = "Scan progress unavailable".into();
                        }
                        cx.notify();
                    });
                    break;
                }
                let percent = task
                    .and_then(|t| t["CurrentProgressPercentage"].as_f64())
                    .filter(|_| running)
                    .map(|n| n.clamp(0., 100.) as f32);
                if this
                    .update(cx, |app, cx| {
                        app.scanning = true;
                        app.scan_progress = percent;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        }));
        cx.notify();
    }

    pub(super) fn admin(&self, section: &'static str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.policy.is_administrator {
            return div().child("Administrator access required").into_any_element();
        }
        let mut nav = div()
            .id("admin-nav")
            .flex()
            .flex_col()
            .w(rems(14.))
            .gap_1()
            .overflow_y_scroll()
            .p_3()
            .child(div().text_xl().mb_3().child("Admin Panel"));
        for &label in SECTIONS {
            nav = nav.child(
                div()
                    .id(label)
                    .flex_shrink_0()
                    .p_2()
                    .rounded_md()
                    .cursor_pointer()
                    .when(label == section, |d| d.bg(rgba(0xffffff22)))
                    .hover(|s| s.bg(rgba(0xffffff18)))
                    .child(label)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.page = Page::Admin(label);
                        app.reload(cx);
                    })),
            );
        }
        let data = &self.content.server_data;
        let user = self.content.admin_user.and_then(|i| data.get(i));
        let fields: &[&str] = match section {
            "General" => &[
                "ServerName",
                "UICulture",
                "QuickConnectAvailable",
                "LibraryScanFanoutConcurrency",
                "ParallelImageEncodingLimit",
                "CachePath",
                "MetadataPath",
            ],
            "Display" => &[
                "DisplaySpecialsWithinSeasons",
                "EnableExternalContentInSuggestions",
                "EnableFolderView",
                "EnableGroupingMoviesIntoCollections",
                "EnableGroupingShowsIntoCollections",
                "UseFileCreationTimeForDateAdded",
            ],
            "Metadata" => &[
                "MetadataCountryCode",
                "PreferredMetadataLanguage",
                "ChapterImageResolution",
                "DummyChapterDuration",
            ],
            "Resume" => &[
                "MinResumePct",
                "MaxResumePct",
                "MinResumeDurationSeconds",
                "MinAudiobookResume",
                "MaxAudiobookResume",
            ],
            "Streaming" => &["RemoteClientBitrateLimit"],
            "NFO" => &[
                "EnableExtraThumbsDuplication",
                "EnablePathSubstitution",
                "SaveImagePathsInNfo",
                "UserId",
            ],
            "Networking" => &[
                "EnableRemoteAccess",
                "EnableIPv4",
                "EnableIPv6",
                "EnableHttps",
                "RequireHttps",
                "InternalHttpPort",
                "InternalHttpsPort",
                "PublicHttpPort",
                "PublicHttpsPort",
                "BaseUrl",
                "LocalNetworkAddresses",
                "LocalNetworkSubnets",
                "KnownProxies",
                "RemoteIPFilter",
                "IsRemoteIPFilterBlacklist",
                "EnablePublishedServerUriByRequest",
            ],
            "Recording settings" => &[
                "GuideDays",
                "RecordingPath",
                "MovieRecordingPath",
                "SeriesRecordingPath",
                "PrePaddingSeconds",
                "PostPaddingSeconds",
                "SaveRecordingImages",
                "SaveRecordingNFO",
            ],
            "Trickplay" => &[
                "EnableHwAcceleration",
                "EnableHwEncoding",
                "EnableKeyFrameOnlyExtraction",
                "Interval",
                "JpegQuality",
                "ProcessPriority",
                "ProcessThreads",
                "Qscale",
                "ScanBehavior",
                "TileHeight",
                "TileWidth",
                "WidthResolutions",
            ],
            "Transcoding" => &[
                "HardwareAccelerationType",
                "HardwareDecodingCodecs",
                "EnableHardwareEncoding",
                "AllowAv1Encoding",
                "AllowHevcEncoding",
                "EnableDecodingColorDepth10Hevc",
                "EnableDecodingColorDepth10Vp9",
                "EnableTonemapping",
                "EnableVppTonemapping",
                "EnableAudioVbr",
                "EnableThrottling",
                "ThrottleDelaySeconds",
                "EnableSegmentDeletion",
                "SegmentKeepSeconds",
                "EncodingThreadCount",
                "EncoderPreset",
                "H264Crf",
                "H265Crf",
                "TranscodingTempPath",
                "EnableSubtitleExtraction",
                "DownMixAudioBoost",
            ],
            "Users" if user.is_some() => &[
                "IsDisabled",
                "IsHidden",
                "IsAdministrator",
                "EnableRemoteAccess",
                "EnableMediaPlayback",
                "EnableAudioPlaybackTranscoding",
                "EnableVideoPlaybackTranscoding",
                "EnablePlaybackRemuxing",
                "EnableContentDownloading",
                "EnableContentDeletion",
                "EnableLiveTvAccess",
                "EnableLiveTvManagement",
                "EnableRemoteControlOfOtherUsers",
                "EnableSharedDeviceControl",
                "EnableAllFolders",
                "EnabledFolders",
                "EnableAllDevices",
                "EnabledDevices",
                "EnableCollectionManagement",
                "EnableSubtitleManagement",
                "EnableLyricManagement",
                "SyncPlayAccess",
                "MaxActiveSessions",
                "MaxParentalRating",
                "BlockUnratedItems",
                "AllowedTags",
                "BlockedTags",
                "AccessSchedules",
            ],
            _ => &[],
        };
        let mut tools = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().text_2xl().child(section))
                    .when(section == "Libraries" && self.scanning, |d| {
                        d.child(
                            Progress::new("scan-progress")
                                .accessibility_label("Library scan")
                                .w(rems(12.))
                                .color(self.styles.custom_color("accent").unwrap_or(rgb(0x00a4dc)))
                                .loading(self.scan_progress.is_none())
                                .value(self.scan_progress.unwrap_or_default()),
                        )
                        .when_some(self.scan_progress, |d, n| {
                            d.child(div().text_sm().child(format!("{n:.0}%")))
                        })
                    }),
            )
            .child(button("refresh-admin", "Refresh").on_click(cx.listener(|app, _, _, cx| app.reload(cx))));
        if section == "Overview" && !self.loading {
            for action in ["Restart server", "Shut down server"] {
                let confirm = self.content.confirm_action == Some(action);
                tools = tools.child(
                    button(
                        action,
                        if confirm {
                            format!("Confirm {action}")
                        } else {
                            action.into()
                        },
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if confirm {
                            app.content.confirm_action = None;
                            app.server_action(cx, move |client| client.admin_action(action, "", ""));
                        } else {
                            app.content.confirm_action = Some(action);
                            cx.notify();
                        }
                    })),
                );
            }
        }
        if section == "Users" && user.is_none() {
            tools = tools.child(button("new-user", "Add user").on_click(
                cx.listener(|app, _, _, cx| app.go(Page::Editor(AdminEditor::NewUser, "New user".into()), cx)),
            ));
        }
        if section == "Libraries" && !self.loading {
            tools = tools.child(button("new-library", "Add library").on_click(
                cx.listener(|app, _, _, cx| app.go(Page::Editor(AdminEditor::NewLibrary, "New library".into()), cx)),
            ));
            if !self.scanning {
                tools = tools.child(button("scan", "Scan libraries").on_click(cx.listener(|app, _, _, cx| {
                    app.library_scan(true, cx);
                })));
            }
        }
        let generation = self.generation.load(std::sync::atomic::Ordering::Relaxed);
        let mut view = div()
            .id(("admin-body", generation))
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .p_6()
            .child(tools);
        if self.loading {
            view = view.child(div().py_4().child("Loading..."));
        } else if !fields.is_empty() && !data.is_null() {
            let values = if let Some(user) = user {
                view = view.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .py_3()
                        .child(button("back-users", "All users").on_click(cx.listener(|app, _, _, cx| {
                            app.content.admin_user = None;
                            app.content.admin_edits.clear();
                            cx.notify();
                        })))
                        .child(user["Name"].as_str().unwrap_or_default().to_owned()),
                );
                &user["Policy"]
            } else if section == "Trickplay" {
                &data["TrickplayOptions"]
            } else {
                data
            };
            let mut inputs = Vec::new();
            let mut areas = Vec::new();
            for &key in fields {
                if key == "MaxParentalRating" {
                    let mut current = ["MaxParentalRating", "MaxParentalSubRating"]
                        .map(|key| self.content.admin_edits.get(key).unwrap_or(&values[key]).clone());
                    let mut choices = self.content.admin_ratings.clone();
                    if !current[0].is_null() && !choices.iter().any(|(score, _)| *score == current) {
                        match choices
                            .iter()
                            .rfind(|(score, _)| score[0].as_i64() <= current[0].as_i64())
                        {
                            Some((score, _)) => current = score.clone(),
                            None => choices.push((current.clone(), "Unknown".into())),
                        }
                    }
                    choices.insert(0, ([Value::Null, Value::Null], "None".into()));
                    view = view.child(
                        Self::media_selector(
                            "Max Parental Rating",
                            choices,
                            current,
                            |app, score| {
                                let Some(index) = app.content.admin_user else { return };
                                for (key, value) in ["MaxParentalRating", "MaxParentalSubRating"].into_iter().zip(score)
                                {
                                    if app.content.server_data[index]["Policy"][key] == value {
                                        app.content.admin_edits.remove(key);
                                    } else {
                                        app.content.admin_edits.insert(key.into(), value);
                                    }
                                }
                            },
                            cx,
                        )
                        .justify_between()
                        .py_2(),
                    );
                    continue;
                }
                let Some(value) = values.get(key).filter(|v| !v.is_null()) else {
                    continue;
                };
                if key == "SyncPlayAccess" {
                    let current = self.content.admin_edits.get(key).unwrap_or(value).clone();
                    let mut choices = vec![
                        (Value::from("None"), "Disabled".into()),
                        (Value::from("JoinGroups"), "Join groups".into()),
                        (Value::from("CreateAndJoinGroups"), "Create and join groups".into()),
                    ];
                    if !choices.iter().any(|(id, _)| id == &current) {
                        choices.push((current.clone(), "Unknown".into()));
                    }
                    view = view.child(
                        Self::media_selector(
                            "SyncPlay Access",
                            choices,
                            current,
                            |app, access| {
                                let Some(index) = app.content.admin_user else { return };
                                if app.content.server_data[index]["Policy"]["SyncPlayAccess"] == access {
                                    app.content.admin_edits.remove("SyncPlayAccess");
                                } else {
                                    app.content.admin_edits.insert("SyncPlayAccess".into(), access);
                                }
                            },
                            cx,
                        )
                        .justify_between()
                        .py_2(),
                    );
                    continue;
                }
                let mut label = String::new();
                for c in key.chars() {
                    if c.is_uppercase() && label.ends_with(char::is_lowercase) {
                        label.push(' ');
                    }
                    label.push(c);
                }
                if key == "RemoteClientBitrateLimit" {
                    label.push_str(" (bps)");
                }
                if value.is_array()
                    && !matches!(
                        key,
                        "EnabledFolders" | "BlockUnratedItems" | "AllowedTags" | "BlockedTags" | "AccessSchedules"
                    )
                {
                    label.push_str(" (JSON)");
                }
                if key == "AccessSchedules" {
                    let schedules = self.content.admin_edits.get(key).unwrap_or(value);
                    let rows = schedules.as_array().cloned().unwrap_or_default();
                    if rows.is_empty() && values["IsAdministrator"] == true {
                        continue;
                    }
                    let mut added = rows.clone();
                    added.push(serde_json::json!({"DayOfWeek": "Everyday", "StartHour": 0, "EndHour": 24}));
                    view = view.child(div().flex().items_center().justify_between().py_2().child(label).child(
                        button("schedule-add", "Add").on_click(cx.listener(move |app, _, _, cx| {
                            app.content.admin_edits.insert(key.into(), added.clone().into());
                            cx.notify();
                        })),
                    ));
                    for (i, schedule) in rows.iter().enumerate() {
                        let [start, end] = ["StartHour", "EndHour"]
                            .map(|field| (schedule[field].as_f64().unwrap_or_default() * 60.).round() as i64);
                        let days = [
                            ("Everyday", "Every day"),
                            ("Weekday", "Weekdays"),
                            ("Weekend", "Weekends"),
                            ("Monday", "Monday"),
                            ("Tuesday", "Tuesday"),
                            ("Wednesday", "Wednesday"),
                            ("Thursday", "Thursday"),
                            ("Friday", "Friday"),
                            ("Saturday", "Saturday"),
                            ("Sunday", "Sunday"),
                        ];
                        let mut row = div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_2()
                            .py_1()
                            .child(Self::dropdown(
                                format!("schedule-{i}-day"),
                                days.map(|(day, name)| (Value::from(day), name.to_owned())).to_vec(),
                                schedule["DayOfWeek"].clone(),
                                move |app, day| {
                                    if let Some(schedule) = app.content.schedule(i) {
                                        schedule["DayOfWeek"] = day;
                                    }
                                },
                                cx,
                            ));
                        for (field, current, from, to) in [
                            ("StartHour", start, 0, 23 * 60 + 30),
                            ("EndHour", end, start + 1, 24 * 60),
                        ] {
                            let times = (0..=48)
                                .map(|n| n * 30)
                                .filter(|time| (from..=to).contains(time))
                                .chain([current])
                                .collect::<std::collections::BTreeSet<i64>>();
                            row = row.child(Self::dropdown(
                                format!("schedule-{i}-{field}"),
                                times
                                    .into_iter()
                                    .map(|time| (time, time_of_day(time, clock_format())))
                                    .collect(),
                                current,
                                move |app, time| {
                                    let Some(schedule) = app.content.schedule(i) else {
                                        return;
                                    };
                                    schedule[field] = (time as f64 / 60.).into();
                                    if field == "StartHour" && time >= end {
                                        schedule["EndHour"] = 24.into();
                                    }
                                },
                                cx,
                            ));
                        }
                        let mut left = rows.clone();
                        left.remove(i);
                        view = view.child(row.child(button(("schedule-remove", i), "Remove").on_click(cx.listener(
                            move |app, _, _, cx| {
                                app.content.admin_edits.insert(key.into(), left.clone().into());
                                cx.notify();
                            },
                        ))));
                    }
                    continue;
                }
                let mut row = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .py_2()
                    .child(label);
                if key == "AllowedTags" || key == "BlockedTags" {
                    let tags = value.as_array().into_iter().flatten().filter_map(Value::as_str);
                    let text = tags.collect::<Vec<_>>().join("\n");
                    let area = window.use_keyed_state(
                        SharedString::from(format!(
                            "admin-{generation}-{}-{key}",
                            self.content.admin_user.unwrap_or_default()
                        )),
                        cx,
                        |window, cx| TextareaState::new(window, cx).default_value(text),
                    );
                    row = row
                        .items_start()
                        .child(div().w(rems(23.)).max_w_full().child(Textarea::new(&area).h(rems(5.))));
                    areas.push((key, value.clone(), area));
                } else if key == "EnabledFolders" || key == "BlockUnratedItems" {
                    let unrated = [
                        ("Movie", "Movies"),
                        ("Series", "Shows"),
                        ("Trailer", "Trailers"),
                        ("Music", "Music"),
                        ("Book", "Books"),
                        ("LiveTvChannel", "Live TV channels"),
                        ("LiveTvProgram", "Live TV programs"),
                        ("ChannelContent", "Channels"),
                        ("Other", "Other"),
                    ]
                    .map(|(id, name)| (id.to_owned(), name.to_owned()))
                    .to_vec();
                    let folders = key == "EnabledFolders";
                    let all = folders
                        && self
                            .content
                            .admin_edits
                            .get("EnableAllFolders")
                            .unwrap_or(&values["EnableAllFolders"])
                            .as_bool()
                            == Some(true);
                    let Some(options) = (if folders {
                        &self.content.admin_folders
                    } else {
                        &Some(unrated)
                    }) else {
                        view = view.child(row.child("Libraries unavailable"));
                        continue;
                    };
                    let selected = self
                        .content
                        .admin_edits
                        .get(key)
                        .unwrap_or(value)
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                    let mut options = options.clone();
                    for id in selected.iter().filter_map(Value::as_str) {
                        if !options.iter().any(|(item, _)| item == id) {
                            options.push((id.to_owned(), format!("Unavailable ({id})")));
                        }
                    }
                    let label = if all {
                        "All folders".into()
                    } else if options.is_empty() {
                        "No libraries".into()
                    } else if selected.len() == 1 {
                        options
                            .iter()
                            .find(|(id, _)| selected[0] == *id)
                            .map(|(_, name)| name.clone())
                            .unwrap_or_else(|| "1 selected".into())
                    } else if selected.is_empty() {
                        "None".into()
                    } else {
                        format!("{} selected", selected.len())
                    };
                    let app = cx.weak_entity();
                    let original = value.clone();
                    let trigger = Button::new((key, 0usize))
                        .label(label)
                        .max_w(rems(23.))
                        .dropdown_caret(true);
                    if all || options.is_empty() {
                        row = row.child(trigger.disabled(true));
                    } else {
                        row = row.child(Popover::new((key, 1usize)).trigger(trigger).content(move |_, _, _| {
                            let mut list = div()
                                .id("folder-options")
                                .w(rems(20.))
                                .max_h(rems(16.))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap_2();
                            for (i, (id, name)) in options.iter().enumerate() {
                                let checked = selected.iter().any(|v| v == id);
                                let id = id.clone();
                                let app = app.clone();
                                let original = original.clone();
                                list = list.child(
                                    Checkbox::new(("folder", i))
                                        .label(name.clone())
                                        .checked(checked)
                                        .on_click(move |on, _, cx| {
                                            let _ = app.update(cx, |app, cx| {
                                                let edits = &mut app.content.admin_edits;
                                                let mut ids = edits
                                                    .get(key)
                                                    .unwrap_or(&original)
                                                    .as_array()
                                                    .cloned()
                                                    .unwrap_or_default();
                                                ids.retain(|v| v != &id);
                                                if *on {
                                                    ids.push(Value::String(id.clone()));
                                                }
                                                if original.as_array().is_some_and(|old| {
                                                    old.len() == ids.len() && old.iter().all(|v| ids.contains(v))
                                                }) {
                                                    edits.remove(key);
                                                } else {
                                                    edits.insert(key.into(), Value::Array(ids));
                                                }
                                                cx.notify();
                                            });
                                        }),
                                );
                            }
                            list
                        }));
                    }
                } else if let Some(flag) = value.as_bool() {
                    let current = self
                        .content
                        .admin_edits
                        .get(key)
                        .and_then(Value::as_bool)
                        .unwrap_or(flag);
                    row = row.child(
                        button(key, if current { "On" } else { "Off" })
                            .min_w_16()
                            .when(current, |d| self.styles.accent(d))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if current == flag {
                                    app.content.admin_edits.insert(key.to_owned(), Value::Bool(!flag));
                                } else {
                                    app.content.admin_edits.remove(key);
                                }
                                cx.notify();
                            })),
                    );
                } else {
                    let initial = value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string());
                    let input = window.use_keyed_state(
                        SharedString::from(format!(
                            "admin-{generation}-{}-{key}",
                            self.content.admin_user.unwrap_or_default()
                        )),
                        cx,
                        |window, cx| InputState::new(window, cx).default_value(initial.clone()),
                    );
                    row = row.child(div().w(rems(23.)).max_w_full().child(Input::new(&input)));
                    inputs.push((key, initial, input, value.is_string()));
                }
                view = view.child(row);
            }
            view = view.child(button("save-config", "Save to server").mt_4().on_click(cx.listener(
                move |app, _, _, cx| {
                    let mut edits = app.content.admin_edits.clone();
                    for (key, initial, input, string) in &inputs {
                        let text = input.read(cx).value().to_string();
                        if &text == initial {
                            continue;
                        }
                        let value = if *string {
                            Value::String(text)
                        } else if let Ok(v) = serde_json::from_str(&text) {
                            v
                        } else {
                            app.notice = format!("Invalid value for {key}");
                            cx.notify();
                            return;
                        };
                        edits.insert(key.to_string(), value);
                    }
                    for (key, initial, area) in &areas {
                        let text = area.read(cx).value();
                        let tags = text.lines().map(str::trim).filter(|tag| !tag.is_empty());
                        let tags = tags.collect::<Value>();
                        if tags != *initial {
                            edits.insert(key.to_string(), tags);
                        }
                    }
                    let data = &app.content.server_data;
                    let original = app.content.admin_user.and_then(|i| data.get(i)).unwrap_or(data).clone();
                    app.server_action(cx, move |client| {
                        client.save_admin_settings(section, &original, &Value::Object(edits))
                    });
                },
            )));
        } else if section == "Server Themes" && data.is_object() {
            let css = window.use_keyed_state(("branding-css", generation), cx, |window, cx| {
                TextareaState::new(window, cx).default_value(data["CustomCss"].as_str().unwrap_or_default().to_owned())
            });
            let disclaimer = window.use_keyed_state(("branding-login", generation), cx, |window, cx| {
                TextareaState::new(window, cx)
                    .default_value(data["LoginDisclaimer"].as_str().unwrap_or_default().to_owned())
            });
            view =
                view.child(div().py_3().child("Login disclaimer"))
                    .child(Textarea::new(&disclaimer).h(rems(6.)))
                    .child(div().py_3().child("Server CSS"))
                    .child(Textarea::new(&css).h(rems(20.)))
                    .child(button("save-branding", "Save to server").mt_3().on_click(cx.listener(
                        move |app, _, _, cx| {
                            let original = app.content.server_data.clone();
                            let css = css.read(cx).value().to_string();
                            let disclaimer = disclaimer.read(cx).value().to_string();
                            app.server_action(cx, move |client| client.update_branding(&original, &css, &disclaimer));
                        },
                    )));
        } else if !data.is_null() {
            if section == "API Keys" || section == "Repositories" {
                let keys = section == "API Keys";
                let name = window.use_keyed_state(("admin-name", generation), cx, |window, cx| {
                    InputState::new(window, cx).placeholder(if keys { "Application name" } else { "Repository name" })
                });
                let url = window.use_keyed_state(("admin-url", generation), cx, |window, cx| {
                    InputState::new(window, cx).placeholder("Manifest URL")
                });
                view = view.child(
                    div()
                        .mt_4()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(div().flex_1().child(Input::new(&name)))
                        .when(!keys, |d| d.child(div().flex_1().child(Input::new(&url))))
                        .child(
                            button("admin-add", if keys { "Create key" } else { "Add repository" }).on_click(
                                cx.listener(move |app, _, _, cx| {
                                    let name = name.read(cx).value().trim().to_string();
                                    let url = url.read(cx).value().trim().to_string();
                                    if name.is_empty() {
                                        app.notice = "Enter a name".into();
                                        cx.notify();
                                        return;
                                    }
                                    if keys {
                                        app.server_action(cx, move |client| {
                                            client.admin_action("Create key", &name, "")
                                        });
                                    } else if url::Url::parse(&url)
                                        .is_ok_and(|u| matches!(u.scheme(), "https" | "http") && u.host().is_some())
                                    {
                                        let original = app.content.server_data.clone();
                                        let mut repos = original.as_array().cloned().unwrap_or_default();
                                        repos.push(serde_json::json!({"Name":name,"Url":url,"Enabled":true}));
                                        app.server_action(cx, move |client| {
                                            client.save_repositories(&original, &repos)
                                        });
                                    } else {
                                        app.notice = "Enter an HTTP or HTTPS manifest URL".into();
                                        cx.notify();
                                    }
                                }),
                            ),
                        ),
                );
            }
            if section == "Backups" {
                let mut actions = div().mt_4().flex().gap_2().items_center().flex_wrap().child("Database");
                for key in ["Metadata", "Subtitles", "Trickplay"] {
                    let enabled = self.content.admin_edits.get(key) == Some(&Value::Bool(true));
                    actions = actions.child(button(key, key).when(enabled, |d| self.styles.accent(d)).on_click(
                        cx.listener(move |app, _, _, cx| {
                            app.content.admin_edits.insert(key.to_owned(), Value::Bool(!enabled));
                            cx.notify();
                        }),
                    ));
                }
                view = view.child(actions.child(button("backup", "Create backup").on_click(cx.listener(
                    |app, _, _, cx| {
                        let flags = Value::Object(app.content.admin_edits.clone());
                        app.server_action(cx, move |client| client.create_backup(&flags));
                    },
                ))));
            }
            let tuners;
            let data = if section == "Live TV settings" {
                view = view.child(button("guide-refresh", "Refresh guide").mt_3().on_click(cx.listener(
                    |app, _, _, cx| app.server_action(cx, |client| client.admin_action("Refresh guide", "", "")),
                )));
                view = view.child(
                    div()
                        .flex()
                        .gap_2()
                        .mt_3()
                        .child(button("add-tuner", "Add tuner").on_click(cx.listener(|app, _, _, cx| {
                            app.go(Page::Editor(AdminEditor::Tuner(String::new()), "New tuner".into()), cx)
                        })))
                        .child(
                            button("add-provider", "Add guide provider").on_click(cx.listener(|app, _, _, cx| {
                                app.go(
                                    Page::Editor(AdminEditor::Provider(String::new()), "New guide provider".into()),
                                    cx,
                                )
                            })),
                        ),
                );
                tuners = Value::Array(
                    ["TunerHosts", "ListingProviders"]
                        .iter()
                        .flat_map(|key| data[*key].as_array().into_iter().flatten().cloned())
                        .collect(),
                );
                &tuners
            } else {
                data
            };
            let rows = data
                .as_array()
                .or_else(|| data["Items"].as_array())
                .map(Vec::as_slice)
                .unwrap_or(std::slice::from_ref(data));
            if rows.is_empty() {
                view = view.child(div().py_4().child("No entries"));
            }
            for (i, row) in rows.iter().enumerate() {
                let value = |key: &str| row[key].as_str().unwrap_or_default();
                let fields: &[&str] = match section {
                    "Overview" => &[
                        "ServerName",
                        "Version",
                        "OperatingSystem",
                        "Architecture",
                        "ProgramDataPath",
                        "CachePath",
                        "LogPath",
                        "TranscodingTempPath",
                    ],
                    "Sessions" => &["UserName", "DeviceName", "Client", "ApplicationVersion"],
                    "Users" => &["Name", "LastActivityDate"],
                    "Scheduled Tasks" => &["Name", "Category", "State", "Description"],
                    "Devices" => &["Name", "AppName", "AppVersion", "LastUserName"],
                    "Server Plugins" => &["Name", "Version", "Status", "Description"],
                    "Libraries" => &["Name", "CollectionType"],
                    "Activity" => &["Name", "Date", "Overview"],
                    "Logs" => &["Name", "DateModified"],
                    "Plugin Catalog" => &["name", "owner", "overview"],
                    "API Keys" => &["AppName", "DateCreated"],
                    "Repositories" => &["Name", "Url"],
                    "Live TV settings" => &["FriendlyName", "Type"],
                    "Backups" => &["DateCreated", "Path"],
                    _ => &["Name"],
                };
                let mut text = div().flex_1().min_w_0();
                for (n, key) in fields.iter().enumerate() {
                    let s = value(key);
                    if s.is_empty() {
                        continue;
                    }
                    let line = if section == "Overview" && n > 0 {
                        format!("{key}   {s}")
                    } else {
                        s.to_string()
                    };
                    text = text.child(div().when(n > 0, |d| d.text_sm().opacity(0.75)).child(line));
                }
                if section == "Users" {
                    text = text.child(if row["Policy"]["IsDisabled"] == true {
                        "Disabled"
                    } else if row["Policy"]["IsAdministrator"] == true {
                        "Administrator"
                    } else {
                        "User"
                    });
                }
                if let Some(item) = row["NowPlayingItem"]["Name"].as_str() {
                    text = text.child(item.to_owned());
                }
                if let Some(paths) = row["Locations"].as_array() {
                    text = text.children(paths.iter().filter_map(|p| p.as_str().map(str::to_owned)));
                }
                let mut card = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p_4()
                    .mt_3()
                    .rounded_lg()
                    .bg(rgba(0x80808018))
                    .child(text);
                let id = value("Id").to_owned();
                let editor = match section {
                    "Server Plugins" if !id.is_empty() && value("Status") == "Active" => Some(AdminEditor::Plugin(id)),
                    "Backups" if !value("Path").is_empty() => Some(AdminEditor::Backup(value("Path").into())),
                    "Devices" if !id.is_empty() => Some(AdminEditor::Device(id)),
                    "Scheduled Tasks" if !id.is_empty() => Some(AdminEditor::Task(id)),
                    "Libraries" if !value("ItemId").is_empty() => Some(AdminEditor::Library(value("ItemId").into())),
                    "Logs" if !value("Name").is_empty() => Some(AdminEditor::Log(value("Name").into())),
                    "Live TV settings" if !id.is_empty() => {
                        if i < self.content.server_data["TunerHosts"].as_array().map_or(0, Vec::len) {
                            Some(AdminEditor::Tuner(id))
                        } else {
                            Some(AdminEditor::Provider(id))
                        }
                    }
                    _ => None,
                };
                if let Some(editor) = editor {
                    let action = match editor {
                        AdminEditor::Backup(_) => "Review restore",
                        AdminEditor::Log(_) => "View",
                        AdminEditor::Task(_) => "Triggers",
                        _ => "Configure",
                    };
                    let title = ["Name", "FriendlyName", "Path", "Type"]
                        .into_iter()
                        .map(value)
                        .find(|v| !v.is_empty())
                        .unwrap_or(section)
                        .to_owned();
                    card = card.child(button(("configure", i), action).on_click(
                        cx.listener(move |app, _, _, cx| app.go(Page::Editor(editor.clone(), title.clone()), cx)),
                    ));
                }
                let actions: &[&str] = match section {
                    "Scheduled Tasks" if value("State") == "Idle" => &["Run"],
                    "Scheduled Tasks" if value("State") == "Running" => &["Stop"],
                    "Server Plugins" if value("Status") == "Disabled" => &["Enable"],
                    "Server Plugins" if value("Status") == "Active" && row["CanUninstall"] == true => &["Disable"],
                    "Sessions" if row["SupportsRemoteControl"] == true && row["NowPlayingItem"].is_object() => {
                        if row["PlayState"]["IsPaused"] == true {
                            &["Unpause", "Stop playback"]
                        } else {
                            &["Pause", "Stop playback"]
                        }
                    }
                    _ => &[],
                };
                if section == "Users" && row["Policy"].is_object() {
                    card = card.child(
                        button(("policy", i), "Access").on_click(cx.listener(move |app, _, _, cx| {
                            app.content.admin_user = Some(i);
                            app.content.admin_edits.clear();
                            cx.notify();
                        })),
                    );
                }
                if section == "API Keys" && !value("AccessToken").is_empty() {
                    card = card.child(
                        button(("copy", i), "Copy key").on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(key) = app.content.server_data["Items"][i]["AccessToken"].as_str() {
                                cx.write_to_clipboard(ClipboardItem::new_string(key.to_owned()));
                            }
                        })),
                    );
                }
                if section == "Repositories"
                    && let Some(enabled) = row["Enabled"].as_bool()
                {
                    card = card.child(
                        button(("repo-enable", i), if enabled { "Disable" } else { "Enable" }).on_click(cx.listener(
                            move |app, _, _, cx| {
                                let original = app.content.server_data.clone();
                                if let Some(mut rows) = original.as_array().cloned()
                                    && i < rows.len()
                                {
                                    rows[i]["Enabled"] = Value::Bool(!enabled);
                                    app.server_action(cx, move |client| client.save_repositories(&original, &rows));
                                }
                            },
                        )),
                    );
                }
                if section == "Libraries" {
                    let name = value("Name").to_owned();
                    card = card.child(
                        button(("rename", i), "Rename").on_click(cx.listener(move |app, _, _, cx| {
                            app.go(
                                Page::Editor(AdminEditor::RenameLibrary(name.clone()), "Rename library".into()),
                                cx,
                            )
                        })),
                    );
                }
                if let Some(action) = match section {
                    "Users"
                        if self
                            .client
                            .as_ref()
                            .and_then(|c| c.user_id().ok())
                            .is_some_and(|id| id != value("Id")) =>
                    {
                        Some("Delete user")
                    }
                    "Devices" => Some("Forget device"),
                    "Libraries" => Some("Remove library"),
                    "Server Plugins" if row["CanUninstall"] == true => Some("Uninstall"),
                    "API Keys" if !value("AccessToken").is_empty() => Some("Revoke"),
                    "Repositories" => Some("Remove"),
                    "Plugin Catalog" if !value("guid").is_empty() => Some("Install"),
                    _ => None,
                } {
                    let confirm = self.content.admin_edits.get(action).and_then(Value::as_u64) == Some(i as u64);
                    card = card.child(
                        button(
                            (action, i),
                            if confirm {
                                format!("Confirm {action}")
                            } else {
                                action.to_string()
                            },
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if !confirm {
                                app.content.admin_edits.clear();
                                app.content.admin_edits.insert(action.into(), Value::from(i));
                                cx.notify();
                                return;
                            }
                            app.content.admin_edits.clear();
                            let original = app.content.server_data.clone();
                            if matches!(action, "Delete user" | "Forget device" | "Remove library" | "Uninstall") {
                                let row = if original.is_array() {
                                    &original[i]
                                } else {
                                    &original["Items"][i]
                                };
                                let id = row[if action == "Remove library" { "Name" } else { "Id" }]
                                    .as_str()
                                    .unwrap_or_default()
                                    .to_string();
                                let version = row["Version"].as_str().unwrap_or_default().to_string();
                                app.server_action(cx, move |client| client.admin_action(action, &id, &version));
                            } else if action == "Remove" {
                                if let Some(mut rows) = original.as_array().cloned()
                                    && i < rows.len()
                                {
                                    rows.remove(i);
                                    app.server_action(cx, move |client| client.save_repositories(&original, &rows));
                                }
                            } else {
                                let row = if action == "Revoke" {
                                    &original["Items"][i]
                                } else {
                                    &original[i]
                                };
                                let id = row[if action == "Revoke" { "AccessToken" } else { "guid" }]
                                    .as_str()
                                    .unwrap_or_default()
                                    .to_owned();
                                let name = row["name"].as_str().unwrap_or_default().to_owned();
                                app.server_action(cx, move |client| client.admin_action(action, &id, &name));
                            }
                        })),
                    );
                }
                for &action in actions {
                    let id = value("Id").to_string();
                    let version = value("Version").to_string();
                    card = card.child(button((action, i), action).on_click(cx.listener(move |app, _, _, cx| {
                        let (id, version) = (id.clone(), version.clone());
                        app.server_action(cx, move |client| client.admin_action(action, &id, &version));
                    })));
                }
                view = view.child(card);
            }
        }
        div().size_full().flex().child(nav).child(view).into_any_element()
    }
}

impl Desktop {
    pub(super) fn admin_editor(
        &self,
        editor: &AdminEditor,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use AdminEditor::*;
        if !self.policy.is_administrator {
            return div().child("Administrator access required").into_any_element();
        }
        let generation = self.generation.load(std::sync::atomic::Ordering::Relaxed);
        let mut view = div()
            .id(("admin-editor", generation))
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .child(
                div()
                    .flex()
                    .gap_4()
                    .items_center()
                    .child(button("back", "Back").on_click(cx.listener(|app, _, _, cx| app.back(cx))))
                    .child(div().text_xl().flex_1().truncate().child(name.to_owned())),
            )
            .child(div().h_4());
        let data = &self.content.server_data;
        if self.loading && data.is_null() {
            return view.child("Loading...").into_any_element();
        }
        if matches!(editor, Log(_)) {
            let text = data.as_str().unwrap_or_default();
            let lines = text.lines().collect::<Vec<_>>();
            let end = lines.len().saturating_sub(self.content.log_offset);
            let start = end.saturating_sub(500);
            let mut pages = div().flex().gap_2().items_center().mb_3();
            for (label, enabled, offset) in [
                ("Older", start > 0, self.content.log_offset + 500),
                (
                    "Newer",
                    self.content.log_offset > 0,
                    self.content.log_offset.saturating_sub(500),
                ),
            ] {
                if enabled {
                    pages = pages.child(button(label, label).on_click(cx.listener(move |app, _, _, cx| {
                        app.content.log_offset = offset;
                        cx.notify();
                    })));
                }
            }
            if end > 0 {
                pages = pages.child(format!("Lines {} - {} of {}", start + 1, end, lines.len()));
            }
            return view
                .child(pages)
                .child(div().text_sm().child(lines[start..end].join("\n")))
                .into_any_element();
        }
        let Some(fields) = data.as_object() else {
            return view.child("No configuration available").into_any_element();
        };
        let backup = matches!(editor, Backup(_));
        let removable = matches!(editor,Tuner(id)|Provider(id) if !id.is_empty());
        let mut inputs = Vec::new();
        let mut areas = Vec::new();
        let mut keys = fields.keys().collect::<Vec<_>>();
        keys.sort_by_key(|k| match k.as_str() {
            "Name" => 0,
            "Type" => 1,
            "FriendlyName" => 2,
            "Url" | "Path" => 3,
            "Username" => 4,
            "Password" => 5,
            _ => 6,
        });
        for (index, key) in keys.into_iter().enumerate() {
            let value = &fields[key];
            let label = key.to_string();
            let control = self.content.admin_edits.get(key).unwrap_or(value);
            let mut row =
                div()
                    .my_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(rems(17.)).flex_shrink_0().child(
                        if matches!(editor, NewLibrary) && key == "Path" {
                            "Server folder".to_owned()
                        } else {
                            label.clone()
                        },
                    ));
            if backup || matches!(editor, Tuner(_) | Provider(_)) && key == "Id" {
                view = view.child(row.child(value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string())));
                continue;
            }
            if key == "Type" && matches!(editor, NewLibrary | Tuner(_) | Provider(_)) {
                let mut choices = if matches!(editor, NewLibrary) {
                    [
                        ("movies", "Movies"),
                        ("tvshows", "Shows"),
                        ("music", "Music"),
                        ("musicvideos", "Music videos"),
                        ("books", "Books"),
                        ("homevideos", "Home videos and photos"),
                        ("", "Mixed"),
                    ]
                    .into_iter()
                    .map(|(id, name)| (id.to_owned(), name.to_owned()))
                    .collect()
                } else if matches!(editor, Provider(_)) {
                    vec![
                        ("xmltv".to_string(), "XMLTV".to_string()),
                        ("SchedulesDirect".into(), "Schedules Direct".into()),
                    ]
                } else {
                    self.content
                        .tuners
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|t| Some((t["Id"].as_str()?.to_string(), t["Name"].as_str()?.to_string())))
                        .collect()
                };
                if choices.is_empty() {
                    choices = vec![("m3u".into(), "M3U".into()), ("hdhomerun".into(), "HDHomeRun".into())];
                }
                let current = control.as_str().unwrap_or_default().to_owned();
                if !choices.iter().any(|(id, _)| id == &current) {
                    choices.push((current.clone(), current.clone()));
                }
                view = view.child(Self::media_selector(
                    "Type",
                    choices,
                    current,
                    |app, kind| {
                        app.content.admin_edits.insert("Type".into(), Value::String(kind));
                    },
                    cx,
                ));
                continue;
            }
            let secret = ["password", "secret", "token", "apikey", "api_key"]
                .iter()
                .any(|s| key.to_lowercase().contains(s));
            if let Some(on) = control.as_bool() {
                row = row.child(
                    button(("flag", index), if on { "On" } else { "Off" })
                        .when(on, |d| self.styles.accent(d))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.content.admin_edits.insert(label.clone(), Value::Bool(!on));
                            cx.notify();
                        })),
                );
            } else if value.is_array() || value.is_object() {
                let initial = serde_json::to_string_pretty(value).unwrap_or_default();
                let area = window.use_keyed_state(
                    SharedString::from(format!("config-{generation}-{index}")),
                    cx,
                    |window, cx| TextareaState::new(window, cx).default_value(initial.clone()),
                );
                let height = (initial.lines().count() as f32 * 1.5 + 2.).clamp(5., 18.);
                row = row.child(div().flex_1().child(Textarea::new(&area).h(rems(height))));
                areas.push((label, initial, area));
            } else {
                let initial = if secret || value.is_null() {
                    String::new()
                } else {
                    value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string())
                };
                let input = window.use_keyed_state(
                    SharedString::from(format!("config-{generation}-{index}")),
                    cx,
                    |window, cx| {
                        let field = InputState::new(window, cx)
                            .masked(secret)
                            .default_value(initial.clone());
                        if secret && value.as_str().is_some_and(|s| !s.is_empty()) {
                            field.placeholder("Unchanged")
                        } else {
                            field
                        }
                    },
                );
                row = row.child(div().flex_1().child(Input::new(&input)));
                inputs.push((label, initial, input));
            }
            view = view.child(row);
        }
        if self.loading {
            return view.child("Saving...").into_any_element();
        }
        let mut actions = div().flex().gap_3().mt_4().items_center();
        if backup {
            view = view.child(
                div()
                    .mt_4()
                    .child("Restoring replaces server data and restarts Jellyfin."),
            );
        }
        for remove in [false, true] {
            if remove && !removable {
                continue;
            }
            let label = if matches!(editor, NewUser) {
                "Create user"
            } else if matches!(editor, NewLibrary) {
                "Create library"
            } else if backup {
                "Restore backup"
            } else if remove {
                "Remove source"
            } else {
                "Save to server"
            };
            let confirm = self.content.confirm_action == Some(label);
            let editor = editor.clone();
            let inputs = inputs.clone();
            let areas = areas.clone();
            actions = actions.child(
                button(
                    label,
                    if confirm {
                        if backup {
                            "Confirm restore and restart"
                        } else {
                            "Confirm removal"
                        }
                    } else {
                        label
                    },
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    if (backup || remove) && !confirm {
                        app.content.confirm_action = Some(label);
                        cx.notify();
                        return;
                    }
                    app.content.confirm_action = None;
                    let original = app.content.server_data.clone();
                    let mut edited = original.clone();
                    if !remove && !backup {
                        for (k, v) in &app.content.admin_edits {
                            edited[k] = v.clone();
                        }
                        for (key, initial, input) in &inputs {
                            let text = input.read(cx).value().to_string();
                            if &text == initial {
                                continue;
                            }
                            edited[key] = if original[key].is_number() {
                                let Ok(number) = text.parse::<serde_json::Number>() else {
                                    app.notice = format!("Invalid number for {key}");
                                    cx.notify();
                                    return;
                                };
                                Value::Number(number)
                            } else {
                                Value::String(text)
                            };
                        }
                        for (key, initial, area) in &areas {
                            let text = area.read(cx).value().to_string();
                            if &text == initial {
                                continue;
                            }
                            match serde_json::from_str::<Value>(&text) {
                                Ok(v)
                                    if v.is_array() == original[key].is_array()
                                        && v.is_object() == original[key].is_object() =>
                                {
                                    edited[key] = v
                                }
                                _ => {
                                    app.notice = format!("Check the JSON for {key}");
                                    cx.notify();
                                    return;
                                }
                            }
                        }
                    }
                    let editor = editor.clone();
                    app.server_action(cx, move |client| {
                        client.apply_editor(&editor, &original, &edited, remove)
                    });
                })),
            );
        }
        if self.content.confirm_action.is_some() {
            actions = actions.child(button("cancel-action", "Cancel").on_click(cx.listener(|app, _, _, cx| {
                app.content.confirm_action = None;
                cx.notify();
            })));
        }
        view.child(actions).into_any_element()
    }
}
