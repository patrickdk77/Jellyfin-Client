use super::*;
use gpui_kit::component::input::{Textarea, TextareaState};
use ui::button;

pub const ROUTES: &[(&str, &str)] = &[
    ("Overview", "#/dashboard"),
    ("Sessions", "#/dashboard"),
    ("Users", "#/dashboard/users"),
    ("Libraries", "#/dashboard/libraries"),
    ("Scheduled Tasks", "#/dashboard/tasks"),
    ("Server Plugins", "#/dashboard/plugins"),
    ("Server Themes", "#/dashboard/branding"),
    ("Devices", "#/dashboard/devices"),
    ("Activity", "#/dashboard/activity"),
    ("Logs", "#/dashboard/logs"),
    ("General", "#/dashboard/settings"),
    ("Networking", "#/dashboard/networking"),
    ("Backups", "#/dashboard/backups"),
    ("API Keys", "#/dashboard/keys"),
    ("Display", "#/dashboard/libraries/display"),
    ("Metadata", "#/dashboard/libraries/metadata"),
    ("NFO", "#/dashboard/libraries/nfo"),
    ("Resume", "#/dashboard/playback/resume"),
    ("Streaming", "#/dashboard/playback/streaming"),
    ("Transcoding", "#/dashboard/playback/transcoding"),
    ("Trickplay", "#/dashboard/playback/trickplay"),
    ("Repositories", "#/dashboard/plugins/repositories"),
    ("Live TV settings", "#/dashboard/livetv"),
    ("Recording settings", "#/dashboard/livetv/recordings"),
];

impl Desktop {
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
        for &(label, _) in ROUTES {
            if label == "General" {
                nav = nav.child(div().mt_4().mb_2().opacity(0.75).child("Server dashboard"));
            }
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
                        if ROUTES
                            .iter()
                            .take_while(|(name, _)| *name != "General")
                            .any(|(name, _)| *name == label)
                        {
                            app.page = Page::Admin(label);
                            app.reload(cx);
                        } else {
                            app.open_server_window(label, cx);
                        }
                    })),
            );
        }
        let data = &self.content.server_data;
        let mut tools = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(div().text_2xl().flex_1().child(section))
            .child(
                button("dashboard", "Open dashboard")
                    .on_click(cx.listener(move |app, _, _, cx| app.open_server_window(section, cx))),
            )
            .child(button("refresh-admin", "Refresh").on_click(cx.listener(|app, _, _, cx| app.reload(cx))));
        if section == "Libraries" && !self.loading {
            tools = tools.child(button("scan", "Scan libraries").on_click(cx.listener(|app, _, _, cx| {
                app.server_action(cx, |client| client.admin_action("Scan libraries", "", ""))
            })));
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
