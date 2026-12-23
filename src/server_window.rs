use super::*;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::process::{Command, Stdio};
use tao::{
    dpi::LogicalSize,
    event::{Event as WindowEventLoop, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use url::Url;

impl Desktop {
    pub(super) fn open_server_window(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(panel) = self.server_windows.get_mut(name)
            && panel.write_all(b"focus\n").is_ok()
        {
            return;
        }
        let Some(client) = &self.client else { return };
        let Some(session) = client.session() else { return };
        let settings = self.store.get();
        let Some(server) = settings.active().filter(|s| s.user_id == session.user_id) else {
            return;
        };
        let credentials = json!({"page":name,"server":{
            "Id":server.id, "Name":server.name, "UserId":session.user_id, "AccessToken":session.token,
            "ManualAddress":client.base_url().as_str().trim_end_matches('/')
        }});
        let result = std::env::current_exe().and_then(|exe| {
            let mut command = Command::new(exe);
            #[cfg(windows)]
            let profile = tempfile::tempdir()?;
            #[cfg(windows)]
            command.env("WEBVIEW2_USER_DATA_FOLDER", profile.path());
            let mut child = command.arg("--server-window").stdin(Stdio::piped()).spawn()?;
            let mut input = child.stdin.take().unwrap();
            writeln!(input, "{credentials}")?;
            cx.spawn(async move |this, cx| {
                let status = loop {
                    match child.try_wait() {
                        Ok(None) => cx.background_executor().timer(Duration::from_secs(1)).await,
                        status => break status,
                    }
                };
                #[cfg(windows)]
                drop(profile);
                if !matches!(status, Ok(Some(s)) if s.success()) {
                    let _ = this.update(cx, |app, cx| {
                        app.notice = "Could not open the server window. Check the system webview installation.".into();
                        cx.notify();
                    });
                }
            })
            .detach();
            Ok(input)
        });
        match result {
            Ok(input) => {
                self.server_windows.insert(name.to_owned(), input);
            }
            Err(e) => self.notice = format!("Could not start {name}: {e}"),
        }
        cx.notify();
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let request: Value = serde_json::from_str(&line)?;
    let server = &request["server"];
    let name = request["page"].as_str().ok_or("Missing page")?;
    let route = match name {
        "Admin Panel" => "#/dashboard",
        "SyncPlay" | "Jellyfin Web" => "#/home",
        "TV Guide" => "#/livetv?tab=1",
        section => admin::ROUTES
            .iter()
            .find(|(label, _)| *label == section)
            .map(|(_, route)| *route)
            .ok_or("Unknown page")?,
    };
    let base = Url::parse(&format!(
        "{}/",
        server["ManualAddress"].as_str().ok_or("Missing address")?
    ))?;
    if !matches!(base.scheme(), "https" | "http") || base.query().is_some() || base.fragment().is_some() {
        return Err("Invalid server address".into());
    }
    let index = base.join("web/index.html")?;
    let url = index.join(route)?;
    let script = format!(
        "(() => {{if(location.origin + location.pathname !== {})return;const server={server};const page={};{} }})();",
        json!(index.as_str()),
        json!(if route.starts_with("#/dashboard") {
            "Admin Panel"
        } else {
            name
        }),
        include_str!("server_window.js")
    );
    let events = EventLoopBuilder::<bool>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(format!("{name} - {}", server["Name"].as_str().unwrap_or("Jellyfin")))
        .with_inner_size(LogicalSize::new(1200., 820.))
        .build(&events)?;
    let builder = wry::WebViewBuilder::new()
        .with_incognito(true)
        .with_devtools(false)
        .with_background_color((16, 16, 16, 255))
        .with_initialization_script(script)
        .with_navigation_handler(move |target| {
            Url::parse(&target).is_ok_and(|url| {
                url.origin() == base.origin()
                    && url.path().starts_with(base.path())
                    && url.username().is_empty()
                    && url.password().is_none()
            })
        })
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_url(url.as_str());
    #[cfg(target_os = "linux")]
    let view = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        builder.build_gtk(window.default_vbox().ok_or("Missing window")?)?
    };
    #[cfg(not(target_os = "linux"))]
    let view = builder.build(&window)?;
    let proxy = events.create_proxy();
    std::thread::spawn(move || {
        for _ in std::io::stdin().lock().lines().map_while(Result::ok) {
            if proxy.send_event(true).is_err() {
                return;
            }
        }
        let _ = proxy.send_event(false);
    });
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            WindowEventLoop::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            }
            | WindowEventLoop::UserEvent(false) => *flow = ControlFlow::Exit,
            WindowEventLoop::UserEvent(true) => {
                window.set_minimized(false);
                window.set_focus();
                let _ = view.focus();
            }
            _ => {}
        }
    });
}
