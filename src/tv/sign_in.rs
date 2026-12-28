use super::{
    entry::{Entry, shown},
    title::Piece,
    *,
};

/// What is at the right side.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Step {
    /// The code for Quick Connect, or what to do with the server that is selected.
    #[default]
    Server,
    Password,
}

/// The page to sign in. The selected server is at `Place::at`, and the selected line at the right at `Place::line`.
#[derive(Default)]
pub(super) struct SignIn {
    step: Step,
    /// The selected server, because others can come while the page is open.
    host: String,
    /// The user has pressed a key on this page.
    is_used: bool,
    opened_at: Option<Instant>,
    /// Asks for a code when the selection has stayed on a server.
    rest: Option<Task<()>>,
    /// The address that was typed for another server.
    typed: SharedString,
}

/// A line at the left side.
struct Host {
    id: String,
    name: String,
    detail: String,
    what: Which,
}

enum Which {
    Title,
    Saved(Box<Server>),
    Found(String),
    Other,
}

const OTHER: &str = texts!("Another server");
const REST: Duration = Duration::from_millis(600);
/// The lines at the left side start here, and their heights with the space between them.
const TOP: f32 = 270.;
const HOST: f32 = 118.;
const TITLE: f32 = 78.;
/// The right side.
const SIDE: f32 = 1020.;
const BUTTON: f32 = 76.;
/// The code with the space above it.
const CODE: f32 = 164.;

/// A page that is not as wide as this shows one side at a time.
const NARROW: f32 = 1900.;
const TITLE_LOOK: &str = "#loginPage page libraryPage standalonePage > padded-left padded-right padded-bottom-page margin-auto-y > <h1 sectionTitle";

const SIGN_IN: &str = texts!("Sign in");
const PASSWORD: &str = texts!("Name and password");
const QUICK: &str = texts!("Quick Connect");
const ADDRESS: &str = texts!("Address");
const NAME: &str = texts!("Name");
const SECRET: &str = texts!("Password");
const FORGOT: &str = texts!("Forgot password");
const PIN: &str = "PIN";
const REDEEM: &str = texts!("Reset password");

impl Host {
    fn height(&self) -> f32 {
        if matches!(self.what, Which::Title) { TITLE } else { HOST }
    }

    fn can_select(&self) -> bool {
        !matches!(self.what, Which::Title)
    }
}

impl Desktop {
    /// The servers where somebody has signed in before, the last one first, and the ones in the network.
    fn tv_hosts(&self) -> Vec<Host> {
        let settings = self.store.get();
        let saved = settings.servers.iter().rev().map(|server| Host {
            id: format!("{} {}", server.id, server.user_id),
            name: server.name.clone(),
            detail: format!("{}, {}", server.user_name, server.address.trim_end_matches('/')),
            what: Which::Saved(Box::new(server.clone())),
        });
        let mut hosts: Vec<_> = saved.collect();
        let is_known = |id: &str| settings.servers.iter().any(|server| server.id == id);
        let mut found = self.found.iter().filter(|server| !is_known(&server.id)).peekable();
        if !hosts.is_empty() && found.peek().is_some() {
            hosts.push(Host {
                id: String::new(),
                name: t!("Servers in your network").into(),
                detail: String::new(),
                what: Which::Title,
            });
        }
        hosts.extend(found.map(|server| Host {
            id: server.id.clone(),
            name: server.name.clone(),
            detail: server.address.clone(),
            what: Which::Found(server.address.clone()),
        }));
        hosts.push(Host {
            id: OTHER.into(),
            name: t(OTHER).into(),
            detail: String::new(),
            what: Which::Other,
        });
        hosts
    }

    /// The app has just started and signs in by itself.
    fn tv_is_starting(&self) -> bool {
        !self.tv.sign_in.is_used && self.loading && self.store.get().active().is_some()
    }

    /// Keeps the selection on its server. The first one that is found gets it, as long as the user has not pressed a key.
    fn tv_keep_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hosts = self.tv_hosts();
        if !matches!(self.tv.place.spot, Spot::Groups | Spot::Lines) {
            self.tv.place = Place {
                spot: Spot::Groups,
                ..Default::default()
            };
            self.tv.sign_in = SignIn {
                opened_at: Some(Instant::now()),
                ..Default::default()
            };
        }
        let is_same = |host: &Host| host.id == self.tv.sign_in.host && host.can_select();
        let same = find(&hosts, self.tv.place.at, is_same);
        let is_free = !self.tv.sign_in.is_used && self.tv.sign_in.host == OTHER;
        match same.filter(|_| !is_free) {
            Some(at) => self.tv.place.at = at,
            None => {
                let first = hosts.iter().position(Host::can_select).unwrap_or(0);
                if hosts[first].id != self.tv.sign_in.host {
                    self.tv_select_host(first, &hosts, window, cx);
                }
            }
        }
    }

    fn tv_select_host(&mut self, at: usize, hosts: &[Host], window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = hosts.get(at) else { return };
        // The error belongs to the server that was selected before, but the first page shows why the start has failed.
        if !self.tv.sign_in.host.is_empty() {
            self.notice.clear();
        }
        if self.tv.sign_in.host == OTHER {
            self.tv.sign_in.typed = self.address.read(cx).value();
        }
        // The password or the PIN was typed for the server before.
        self.tv_leave_reset(window, cx);
        self.tv.place.at = at;
        self.tv.place.line = 0;
        self.tv.place.line_id.clear();
        self.tv.sign_in.host.clone_from(&host.id);
        self.tv.sign_in.step = Step::Server;
        match &host.what {
            Which::Saved(server) => {
                let (address, name) = (server.address.clone(), server.user_name.clone());
                self.address
                    .update(cx, |input, cx| input.set_value(address, window, cx));
                self.username.update(cx, |input, cx| input.set_value(name, window, cx));
            }
            Which::Found(address) => {
                let address = address.clone();
                self.address
                    .update(cx, |input, cx| input.set_value(address, window, cx));
                self.username.update(cx, |input, cx| input.set_value("", window, cx));
                self.tv.sign_in.rest = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(REST).await;
                    let _ = this.update_in(cx, |app, window, cx| app.tv_ask_code(window, cx));
                }));
            }
            Which::Other => {
                let address = self.tv.sign_in.typed.clone();
                self.address
                    .update(cx, |input, cx| input.set_value(address, window, cx));
                self.username.update(cx, |input, cx| input.set_value("", window, cx));
            }
            Which::Title => {}
        }
        cx.notify();
    }

    /// Asks the server for a code, and waits until somebody has entered it on another device.
    fn tv_ask_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The code can be on its way or on the screen already.
        if self.quick_code.is_some() {
            return;
        }
        self.tv_stop_sign_in(cx);
        self.tv.sign_in.step = Step::Server;
        self.quick_browser = false;
        self.login(None, true, window, cx);
    }

    /// Stops what waits for the server.
    pub(crate) fn tv_stop_sign_in(&mut self, cx: &mut Context<Self>) {
        self.tv.sign_in.rest = None;
        self.request = None;
        self.quick_code = None;
        self.loading = false;
        cx.notify();
    }

    /// What can be selected at the right side.
    fn tv_sign_in_lines(&self) -> Vec<Entry> {
        // The English names find the lines again.
        let lines = self.tv_sign_in_entries().into_iter();
        let translated = lines.map(|line| Entry {
            name: known(&line.name),
            ..line
        });
        translated.collect()
    }

    fn tv_sign_in_entries(&self) -> Vec<Entry> {
        // Another OK on the button does nothing until the server has answered. On a field it would stop the request.
        let ask = |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            app.tv_go_to(QUICK);
            app.tv_ask_code(window, cx);
        };
        let password = |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            app.tv_stop_sign_in(cx);
            app.notice.clear();
            app.tv.sign_in.step = Step::Password;
            let is_named = !app.username.read(cx).value().is_empty();
            app.tv_select_set(if is_named { SECRET } else { NAME });
        };
        let sign_in = |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            app.tv_go_to(SIGN_IN);
            app.login(None, false, window, cx);
        };
        if self.reset.is_some() {
            let redeem = |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                app.tv_go_to(REDEEM);
                app.redeem_pin(window, cx);
            };
            let cancel = |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| app.tv_cancel_reset(window, cx);
            return vec![
                Entry::field(PIN, &self.password, redeem),
                Entry::press(REDEEM, redeem),
                Entry::press(texts!("Cancel"), cancel),
            ];
        }
        if self.tv.sign_in.step == Step::Password {
            let next = |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                app.tv_select_set(SECRET);
                app.tv_type(&app.password.clone(), window, cx);
            };
            return vec![
                Entry::field(NAME, &self.username, next),
                Entry::secret(SECRET, &self.password, sign_in),
                Entry::press(SIGN_IN, sign_in),
                Entry::press(FORGOT, |app, window, cx| app.forgot_password(window, cx)),
                Entry::press(QUICK, ask),
            ];
        }
        let hosts = self.tv_hosts();
        let host = hosts.get(self.tv.place.at).map(|host| &host.what);
        let mut lines = Vec::new();
        if matches!(host, Some(Which::Other)) {
            lines.push(Entry::field(ADDRESS, &self.address, ask));
        }
        let name = match host {
            Some(Which::Other) => texts!("Connect"),
            Some(Which::Found(_)) if !self.notice.is_empty() => texts!("Try again"),
            _ => QUICK,
        };
        // It is the same line with every name, so the selection stays on it until the code or an error is here.
        if self.quick_code.as_ref().is_none_or(String::is_empty) {
            lines.push(Entry {
                id: QUICK.into(),
                ..Entry::press(name, ask)
            });
        }
        lines.push(Entry::press(PASSWORD, password));
        lines
    }

    /// Selects a line although the user has not gone there.
    fn tv_go_to(&mut self, id: &str) {
        self.tv_select_set(id);
        self.tv.moved_at = Some(Instant::now());
    }

    /// The server has written a PIN into a file, or it has taken the PIN as the new password.
    pub(crate) fn tv_follow_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reset.is_none() {
            return self.tv_go_to(SIGN_IN);
        }
        self.tv_select_set(PIN);
        self.tv_type(&self.password.clone(), window, cx);
    }

    fn tv_cancel_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tv_leave_reset(window, cx);
        self.tv_go_to(FORGOT);
    }

    fn tv_leave_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tv_stop_sign_in(cx);
        self.reset = None;
        self.password.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.set_masked(true, window, cx);
        });
    }

    pub(super) fn tv_sign_in_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.tv_is_starting() {
            if key == "escape" {
                self.tv_stop_sign_in(cx);
                self.find_servers(cx);
            }
            return true;
        }
        self.tv_keep_host(window, cx);
        // The second press of OK on "Select Server" is not meant for the first server.
        if key == "enter" && self.tv.sign_in.opened_at.is_some_and(|at| at.elapsed() < SECOND_PRESS) {
            return true;
        }
        self.tv.sign_in.is_used = true;
        let hosts = self.tv_hosts();
        let lines = self.tv_sign_in_lines();
        self.tv_keep_set(&lines);
        if self.tv.is_late(key) {
            return true;
        }
        let (at, line) = (self.tv.place.at, self.tv.place.line);
        if self.tv.place.spot == Spot::Groups {
            let next = match key {
                "up" => (0..at).rev().find(|n| hosts[*n].can_select()),
                "down" => (at + 1..hosts.len()).find(|n| hosts[*n].can_select()),
                "enter" => {
                    self.tv_press_host(&hosts[at], window, cx);
                    None
                }
                "right" => {
                    self.tv.place.spot = Spot::Lines;
                    None
                }
                "escape" => return false,
                _ => None,
            };
            if let Some(next) = next {
                self.tv_select_host(next, &hosts, window, cx);
            }
            return true;
        }
        let next = match key {
            "up" => line.checked_sub(1),
            "down" => Some(line + 1).filter(|next| *next < lines.len()),
            "enter" => {
                self.tv_press_line(&lines[line], window, cx);
                None
            }
            "escape" if self.reset.is_some() => {
                self.tv_cancel_reset(window, cx);
                None
            }
            "escape" if self.tv.sign_in.step == Step::Password => {
                self.tv_stop_sign_in(cx);
                self.notice.clear();
                self.tv.sign_in.step = Step::Server;
                self.tv_select_set(PASSWORD);
                None
            }
            "left" | "escape" => {
                self.tv.place.spot = Spot::Groups;
                None
            }
            _ => None,
        };
        if let Some(next) = next {
            self.tv.place.line = next;
            self.tv.place.line_id.clone_from(&lines[next].id);
        }
        true
    }

    fn tv_press_host(&mut self, host: &Host, window: &mut Window, cx: &mut Context<Self>) {
        match &host.what {
            // The app signs in there already.
            Which::Saved(_) if self.loading && self.quick_code.is_none() && self.tv.sign_in.step == Step::Server => {}
            Which::Saved(server) => {
                self.tv_stop_sign_in(cx);
                self.login(Some((**server).clone()), false, window, cx);
            }
            Which::Found(_) => {
                self.tv_ask_code(window, cx);
                if self.tv.screen.0 < NARROW {
                    self.tv.place.spot = Spot::Lines;
                }
            }
            Which::Other => {
                self.tv.place.spot = Spot::Lines;
                self.tv_select_set(ADDRESS);
            }
            Which::Title => {}
        }
    }

    fn tv_press_line(&mut self, line: &Entry, window: &mut Window, cx: &mut Context<Self>) {
        if line.typed().is_some() {
            // Another address or name needs another code.
            self.tv_stop_sign_in(cx);
            self.notice.clear();
        }
        if line.id == ADDRESS {
            // The name and the password were typed for the old address.
            for field in [&self.username, &self.password] {
                field.update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
        self.tv_press_set(line, window, cx);
    }

    /// The button of the keyboard that goes on.
    pub(super) fn tv_typed_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let lines = self.tv_sign_in_lines();
        self.tv_keep_set(&lines);
        self.focus.focus(window, cx);
        if let Some((_, done, _)) = lines.get(self.tv.place.line).and_then(Entry::typed) {
            done(self, window, cx);
        }
        true
    }

    pub(super) fn tv_click_sign_in(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tv.sign_in.is_used = true;
        let lines = self.tv_sign_in_lines();
        if let Some(line) = lines.get(n) {
            self.tv.place.spot = Spot::Lines;
            self.tv.place.line = n;
            self.tv.place.line_id.clone_from(&line.id);
            self.tv_press_line(line, window, cx);
        }
    }

    pub(super) fn tv_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let paint = self.tv.paint;
        let (screen, bottom) = self.tv.screen;
        let text = |size: f32, height: f32| div().text_size(u(size)).line_height(u(height));
        if self.tv_is_starting() {
            let settings = self.store.get();
            let name = settings.active().map(|server| server.name.clone()).unwrap_or_default();
            let place = div().size_full().flex().items_center().justify_center();
            return place.child(
                text(36., 50.)
                    .text_color(paint.dim(0.72))
                    .child(t!("Connecting to %{server}", server = name)),
            );
        }
        self.tv_keep_host(window, cx);
        if self.reset.is_some() {
            self.tv.place.spot = Spot::Lines;
        }
        let lines = self.tv_sign_in_lines();
        self.tv_keep_set(&lines);
        let is_left = self.tv.place.spot == Spot::Groups;
        // A large interface scale leaves no room for both sides.
        let is_narrow = screen < NARROW;
        let hosts = (is_left || !is_narrow).then(|| self.tv_draw_hosts(cx));
        let side = if is_narrow { LEFT } else { SIDE };
        let right = (!is_left || !is_narrow).then(|| self.tv_draw_side(&lines, screen - side - RIGHT, window, cx));
        let right = right.map(|right| div().absolute().left(u(side)).top(u(self.tv_side_top())).child(right));
        let line = div().absolute().left(u(920.)).top(u(110.)).w(u(2.)).h(u(bottom - 220.));
        let toast = (is_narrow && is_left && !self.notice.is_empty()).then(|| self.tv_toast(&self.notice, 54.));
        div()
            .size_full()
            .children(hosts)
            .when(!is_narrow, |d| d.child(line.bg(paint.dim(0.12))))
            .children(right)
            .children(toast)
    }

    /// The left side with the servers.
    fn tv_draw_hosts(&self, cx: &mut Context<Self>) -> Div {
        let paint = &self.tv.paint;
        let bottom = self.tv.screen.1;
        let (hosts, at) = (self.tv_hosts(), self.tv.place.at);
        let is_here = self.tv_selects(Spot::Groups);
        let has_saved = matches!(hosts[0].what, Which::Saved(_));
        let about = match (has_saved, self.found.is_empty()) {
            (true, _) => t!("Go on as"),
            (false, false) => t!("Servers in your network"),
            (false, true) => t!("Looking for servers in your network"),
        };
        let heights: Vec<_> = hosts.iter().map(Host::height).collect();
        let shown = shown(&heights, at, bottom - TOP - 54.);
        let is_more = shown.end < hosts.len();
        let mut y = TOP;
        let mut parts = Vec::new();
        for (slot, n) in shown.enumerate() {
            let host = &hosts[n];
            let key = key((&host.id, &host.name, &host.detail, n, n == at, is_here));
            let (name, detail) = (host.name.clone(), host.detail.clone());
            let icon = match host.what {
                Which::Title => None,
                Which::Other => Some(IconName::Search),
                _ => Some(IconName::Tv),
            };
            let part = self.tv_part(("host", slot), key, (660., heights[n]), cx, || {
                move |app, _, cx| {
                    let draw = app.tv_draw_host(&name, &detail, icon, n == at, is_here);
                    let press = cx.listener(move |app, _, window, cx| app.tv_click_host(n, window, cx));
                    draw.on_mouse_down(MouseButton::Left, press).into_any_element()
                }
            });
            parts.push(div().absolute().left(u(LEFT - 16.)).top(u(y)).child(part));
            y += heights[n];
        }
        parts.extend(is_more.then(|| self.tv_draw_more((LEFT - 16., 660.), bottom - 54.)));
        let title = div()
            .absolute()
            .left(u(LEFT))
            .top(u(110.))
            .text_size(u(56.))
            .line_height(u(76.))
            .font_weight(FontWeight::BOLD)
            .child(t!("Welcome"));
        let about = div()
            .absolute()
            .left(u(LEFT))
            .top(u(198.))
            .text_size(u(30.))
            .line_height(u(42.))
            .text_color(paint.dim(0.72))
            .child(about);
        div()
            .child(marked(self.styles.look(title, TITLE_LOOK)))
            .child(about)
            .children(parts)
    }

    /// The right side: what to do, the code, what the server has answered, and the lines.
    fn tv_draw_side(&self, lines: &[Entry], width: f32, window: &Window, cx: &mut Context<Self>) -> Div {
        const HEAD: f32 = 54.;
        const STATE: f32 = 64.;
        let paint = &self.tv.paint;
        let width = width.max(1.);
        let room = self.tv.screen.1 - self.tv_side_top() - 54.;
        let text = |size: f32, height: f32| div().text_size(u(size)).line_height(u(height));
        let rows = |text: &str| (letters(text) as f32 / (width * 0.07)).ceil().clamp(1., 3.);
        let hosts = self.tv_hosts();
        let (title, about) = self.tv_sign_in_words(&hosts[self.tv.place.at], cx);
        let title = text(40., HEAD).truncate().font_weight(FontWeight::BOLD).child(title);
        let about_height = 14. + 44. * rows(&about);
        let about = text(28., 44.).h(u(about_height)).pt(u(14.)).line_clamp(3).child(about);
        let about = about.text_color(paint.dim(0.72));
        let state = |state: &'static str| {
            let line = text(26., 36.).h(u(STATE)).pt(u(STATE - 36.));
            line.text_color(paint.dim(0.5)).child(state)
        };
        let is_typing = self.tv_is_typing(window, cx);
        // What the server has answered goes away while the user types something else.
        let (answer, answer_height) = match &self.quick_code {
            _ if is_typing => (Vec::new(), 0.),
            Some(code) if code.is_empty() => (vec![state(t!("Connecting..."))], STATE),
            Some(code) => (
                vec![self.tv_draw_code(code), state(t!("Waiting for the code"))],
                CODE + STATE,
            ),
            None if !self.notice.is_empty() => {
                let height = 24. + 40. * rows(&self.notice);
                let is_good = self.notice == t(PIN_TAKEN);
                let color = if is_good { paint.dim(0.72) } else { paint.error() };
                let answer = text(28., 40.).h(u(height)).pt(u(24.)).line_clamp(3).text_color(color);
                (vec![answer.child(self.notice.clone())], height)
            }
            None if self.loading => (vec![state(t!("Connecting..."))], STATE),
            None => (Vec::new(), 0.),
        };
        let heights = lines.iter().map(|line| if line.typed().is_some() { 106. } else { 94. });
        let heights: Vec<_> = heights.collect();
        let line = self.tv.place.line;
        // On a screen with little room the lines are more important than the text.
        let least = HEAD + answer_height + 26. + heights.iter().sum::<f32>();
        let has_about = least + about_height <= room || (!is_typing && self.quick_code.is_some());
        let head = HEAD + answer_height + 26. + if has_about { about_height } else { 0. };
        let shown = shown(&heights, line, room - head);
        let is_more = shown.end < lines.len();
        let rows = shown.map(|n| {
            let (entry, is_selected) = (&lines[n], self.tv_selects(Spot::Lines) && n == line);
            let row = if entry.typed().is_some() {
                let size = (width.min(1000.), 88.);
                let field = self.tv_entry_part((n, n), entry, is_selected, size, window, cx);
                div().rounded(u(16.)).bg(paint.dim(0.08)).child(field)
            } else {
                self.tv_draw_press(n, entry, is_selected, cx)
            };
            row.mt(u(18.))
        });
        let rows: Vec<_> = rows.collect();
        div()
            .relative()
            .w(u(width))
            .child(marked(self.styles.look(title, TITLE_LOOK)))
            .when(has_about, |d| d.child(about))
            .children(answer)
            .child(div().pt(u(26.)).flex().flex_col().items_start().children(rows))
            .when(is_more, |d| d.child(self.tv_draw_more((0., width.min(1000.)), room)))
    }

    fn tv_side_top(&self) -> f32 {
        if self.tv.screen.1 < 900. { 60. } else { 122. }
    }

    /// The title at the right side and what to do there.
    fn tv_sign_in_words(&self, host: &Host, cx: &App) -> (String, String) {
        if let Some((_, file)) = &self.reset {
            let text = t!("Enter the PIN from this file on the server: %{file}", file = file);
            return (t!("New password").into(), text);
        }
        if self.tv.sign_in.step == Step::Password {
            let address = self.address.read(cx).value();
            return (t(PASSWORD).into(), t!("Your account on %{address}", address = address));
        }
        let phone = t!(
            "Open Jellyfin on a phone or computer where you are signed in. Go to your profile, Quick Connect, and \
                     enter this code."
        );
        match &host.what {
            _ if self.quick_code.is_some() => (t!("Sign in with your phone").into(), phone.into()),
            Which::Saved(server) => {
                let text = t!(
                    "Press OK to go on as %{user}. For another account use one of these.",
                    user = server.user_name
                );
                (host.name.clone(), text)
            }
            Which::Other => {
                let text = t!("Enter the address that you use in a browser, like jellyfin.example.com or 192.0.2.10.");
                (t(OTHER).into(), text.into())
            }
            _ => (
                host.name.clone(),
                t!("Sign in with a phone, or with your name and password.").into(),
            ),
        }
    }

    fn tv_click_host(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tv.sign_in.is_used = true;
        let hosts = self.tv_hosts();
        let Some(host) = hosts.get(n).filter(|host| host.can_select()) else {
            return;
        };
        self.tv.place.spot = Spot::Groups;
        if self.tv.place.at != n {
            self.tv_select_host(n, &hosts, window, cx);
        }
        self.tv_press_host(host, window, cx);
        cx.notify();
    }

    fn tv_draw_host(&self, name: &str, detail: &str, icon: Option<IconName>, is_open: bool, is_here: bool) -> Div {
        const LOOK: &str = "#selectServerPage page libraryPage standalonePage > padded-left padded-right padded-bottom-page margin-auto-y > itemsContainer vertical-wrap centered > card overflowSquareCard > cardBox";
        let paint = &self.tv.paint;
        let Some(icon) = icon else {
            let title = div()
                .size_full()
                .px(u(16.))
                .pb(u(14.))
                .flex()
                .items_end()
                .text_size(u(30.));
            return title
                .line_height(u(42.))
                .text_color(paint.dim(0.72))
                .child(name.to_owned());
        };
        let strength = match (is_open, detail.is_empty()) {
            (true, _) => 0.16,
            (false, true) => 0.,
            _ => 0.08,
        };
        let line = div()
            .h(u(HOST - 14.))
            .rounded(u(16.))
            .px(u(32.))
            .gap(u(26.))
            .flex()
            .items_center()
            .text_size(u(30.))
            .line_height(u(41.))
            .bg(paint.dim(strength));
        let line = calm(self.styles.look(line, LOOK).rounded(u(16.)), paint);
        let is_selected = is_open && is_here;
        let soft = if is_selected {
            paint.on_fill.opacity(0.7)
        } else {
            paint.dim(0.62)
        };
        let detail = (!detail.is_empty()).then(|| {
            let line = div().truncate().text_size(u(24.)).line_height(u(33.));
            line.font_weight(FontWeight::NORMAL)
                .text_color(soft)
                .child(detail.to_owned())
        });
        let names = div()
            .flex_1()
            .min_w_0()
            .child(div().truncate().child(name.to_owned()))
            .children(detail);
        div().child(
            button(line, paint, is_selected)
                .child(Icon::new(icon).size(u(36.)))
                .child(names),
        )
    }

    fn tv_draw_code(&self, code: &str) -> Div {
        let digit = |digit: char| {
            div()
                .w(u(92.))
                .h(u(120.))
                .rounded(u(14.))
                .bg(self.tv.paint.dim(0.1))
                .flex()
                .items_center()
                .justify_center()
                .text_size(u(68.))
                .line_height(u(92.))
                .font_weight(FontWeight::BOLD)
                .child(digit.to_string())
        };
        div()
            .h(u(CODE))
            .pt(u(CODE - 120.))
            .flex()
            .gap(u(16.))
            .children(code.chars().map(digit))
    }

    fn tv_draw_press(&self, n: usize, entry: &Entry, is_selected: bool, cx: &mut Context<Self>) -> Div {
        const LOOK: &str = "#loginPage page libraryPage standalonePage > padded-left padded-right padded-bottom-page margin-auto-y > <button raised cancel block btnManual emby-button";
        let is_one_of = |names: [&'static str; 2]| names.iter().any(|name| entry.name == t(name));
        let icon = if is_one_of([PASSWORD, SIGN_IN]) {
            IconName::Users
        } else if is_one_of([QUICK, "Connect"]) {
            IconName::Tv
        } else if entry.name == t!("Cancel") {
            IconName::Close
        } else {
            IconName::RotateCcw
        };
        let piece = Piece::new(Some((icon, 34.)), entry.name.clone());
        let press = cx.listener(move |app: &mut Self, _: &MouseDownEvent, window, cx| {
            app.tv_click_sign_in(n, window, cx);
            cx.notify();
        });
        self.tv_button(&piece, is_selected, BUTTON, LOOK)
            .on_mouse_down(MouseButton::Left, press)
    }
}
