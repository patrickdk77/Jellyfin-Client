//! The way into the app on a phone: the servers, the address of another one, and the four ways to sign in.

use super::{
    Screen, is_phone,
    parts::{End, Entry, Kind, Look, words},
};
use crate::{
    Desktop, PIN_TAKEN, has_browser,
    look::{self, Part, Place},
};
use gpui_kit::{
    assets::IconName,
    component::{Icon, Sizable, spinner::Spinner},
    prelude::*,
    *,
};
use jfc_core::{api::Client, store::Server};
use jfc_text::t;

/// The colors behind the first letter of an account.
const FACES: [u32; 3] = [0x3f5f80, 0x7a4b63, 0x4b7a5a];
/// How wide a form is on a tablet, in dp.
const WIDTH: f32 = 480.;
/// A server or an account, and one of the other ways to sign in.
const HOST: f32 = 68.;
const WAY: f32 = 64.;
/// With this height above the keyboard there is room for the line with the title too.
const TITLED: f32 = 148.;

/// What the page asks for. A code, a PIN and a start that takes its time stand over it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Step {
    #[default]
    Servers,
    Address,
    /// The name and the password, or another way.
    Ways,
}

/// The page to sign in.
#[derive(Default)]
pub(super) struct SignIn {
    step: Step,
    /// The name and the address of the server.
    host: [String; 2],
    /// Somebody has typed the address.
    is_typed: bool,
    /// What stood in the field for the address before a server of the network went into it.
    kept: Option<SharedString>,
}

/// A form with its title and its buttons. On a phone on its side `right` stands next to `left`.
struct Form {
    title: &'static str,
    left: Div,
    right: Option<Div>,
    /// These stay at the lower end, above the keyboard.
    foot: Vec<AnyElement>,
}

impl Screen {
    /// A phone on its side with nothing over the page.
    fn has_halves(&self) -> bool {
        self.has_rail() && !self.is_tablet() && self.keyboard == px(0.)
    }
}

/// How far Back goes from here. `None` leaves the app.
fn before(step: Step, is_typed: bool) -> Option<Step> {
    match step {
        Step::Servers => None,
        Step::Ways if is_typed => Some(Step::Address),
        Step::Address | Step::Ways => Some(Step::Servers),
    }
}

impl Desktop {
    /// Goes to the name and the password for this server.
    fn phone_open_ways(
        &mut self,
        [name, address]: [String; 2],
        user: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_other = self.phone.sign_in.host[1] != address;
        // The address is not one that the user goes away to.
        self.asked = Some(address.clone());
        self.address
            .update(cx, |field, cx| field.set_value(address.clone(), window, cx));
        if user.is_some() || is_other {
            let user = user.unwrap_or_default();
            self.username.update(cx, |field, cx| field.set_value(user, window, cx));
        }
        self.password.update(cx, |field, cx| {
            field.set_value("", window, cx);
            field.set_masked(true, window, cx);
        });
        self.phone.sign_in.host = [name, address];
        self.phone.sign_in.step = Step::Ways;
        self.scroll.set_offset(Point::default());
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The server does not take what the app has saved for this account any more, so the user types the password.
    pub(crate) fn phone_asks_again(&mut self, server: Server, window: &mut Window, cx: &mut Context<Self>) {
        self.phone.sign_in.is_typed = false;
        let host = [server.name, server.address.trim_end_matches('/').to_owned()];
        self.phone_open_ways(host, Some(server.user_name), window, cx);
    }

    /// Asks the server at the address in the field who it is.
    pub(crate) fn phone_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let address = self.address.read(cx).value().trim().to_owned();
        if self.loading || address.is_empty() {
            return;
        }
        // Another letter in the field stops it.
        self.asked = Some(address.clone());
        self.loading = true;
        self.notice.clear();
        cx.notify();
        let device = self.store.get().device_id.clone();
        let task = cx.background_spawn(async move { Client::connect(&address, &device) });
        self.request = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.loading = false;
                match answer {
                    Ok((client, info)) => {
                        let address = client.base_url().as_str().trim_end_matches('/').to_owned();
                        app.phone.sign_in.is_typed = true;
                        app.phone_open_ways([info.server_name, address], None, window, cx);
                    }
                    Err(error) => app.notice = error.to_string(),
                }
                cx.notify();
            });
        }));
    }

    /// Back on the page to sign in. False if there is nothing to go back to.
    pub(crate) fn phone_leaves_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !is_phone() || self.client.is_some() {
            return false;
        }
        let has_code = self.quick_code.is_some();
        let has_reset = self.reset.take().is_some();
        if has_reset {
            self.password.update(cx, |field, cx| {
                field.set_value("", window, cx);
                field.set_masked(true, window, cx);
            });
        }
        let state = &mut self.phone.sign_in;
        if !has_code && !has_reset {
            let Some(step) = before(state.step, state.is_typed) else {
                return false;
            };
            state.step = step;
        }
        self.tv_stop_sign_in(cx);
        self.notice.clear();
        self.scroll.set_offset(Point::default());
        self.focus.focus(window, cx);
        true
    }

    /// The page to sign in. The bars of the system and the keyboard are over the window here.
    pub(crate) fn phone_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !is_phone() || self.client.is_some() {
            return None;
        }
        let screen = &Screen::of(window);
        let look = &self.phone_look();
        if let Some(name) = self.signing_in.clone() {
            return Some(self.phone_starting(name, look, screen, window, cx));
        }
        let form = if self.quick_code.is_some() {
            self.phone_code(look, screen, cx)
        } else if let Some((_, file)) = self.reset.clone() {
            self.phone_pin(file, look, screen, window, cx)
        } else {
            match self.phone.sign_in.step {
                Step::Servers => self.phone_servers(look, screen, window, cx),
                Step::Address => self.phone_address(look, screen, window, cx),
                Step::Ways => self.phone_ways(look, screen, window, cx),
            }
        };
        Some(self.phone_form(form, screen, cx))
    }

    fn phone_form(&self, form: Form, screen: &Screen, cx: &mut Context<Self>) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let Form {
            title,
            left,
            right,
            foot,
        } = form;
        let is_low = screen.is_low();
        let room = screen.size.height - screen.safe.top - screen.keyboard;
        let has_line = !title.is_empty() && (!is_low || room >= side(TITLED));
        let line = has_line.then(|| {
            let back = self.phone_button(screen, "back", Icon::new(IconName::ArrowLeft), 24.);
            let back = back.role(Role::Button).aria_label(t!("Back"));
            let back = back.on_click(cx.listener(|app, _, window, cx| {
                app.phone_leaves_sign_in(window, cx);
            }));
            let title = words(side(20.), 1.35).font_weight(FontWeight::SEMIBOLD).child(title);
            let line = div().flex_none().h(side(48.)).pr(side(16.)).flex().items_center();
            line.child(back).child(title.flex_1().min_w_0())
        });
        let body = if right.is_some() && screen.has_halves() {
            let half = |part: Div| div().flex_1().min_w_0().child(part);
            let row = div().px(side(8.)).flex().gap(side(16.));
            row.child(half(left)).children(right.map(half))
        } else {
            let column = div().w_full().max_w(side(WIDTH)).mx_auto();
            column.child(left).children(right)
        };
        let page = div()
            .id("sign-in")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(body.pb(side(12.)));
        let foot = (!foot.is_empty()).then(|| {
            let foot = div().flex_none().w_full().px(side(16.)).children(foot);
            let foot = if is_low {
                foot.pb(side(8.))
            } else {
                foot.max_w(side(WIDTH)).mx_auto().pt(side(8.)).pb(side(20.))
            };
            foot.flex().flex_col().gap(side(10.))
        });
        let content = div().flex_1().min_h_0().flex().flex_col();
        let content = content.children(line).child(page).children(foot);
        let form = div().size_full().flex().flex_col();
        let frame = Part::SignIn.at(Place::Home);
        // With a picture behind everything the words lie on a panel.
        let is_framed = frame.is_boxed();
        div()
            .size_full()
            .pt(screen.safe.top)
            .pl(screen.safe.left)
            .pr(screen.safe.right)
            .pb(screen.keyboard.max(screen.safe.bottom))
            .child(match is_framed {
                true => form.child(frame.dress(content.p(side(4.))).m(side(8.))),
                false => form.child(content),
            })
            .into_any_element()
    }

    /// What the server has answered, above the button that has asked it.
    fn phone_answer(&self, look: &Look, screen: &Screen) -> Option<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let is_good = self.notice == jfc_text::t(PIN_TAKEN);
        let color = if is_good { look.soft(0.72) } else { look.error() };
        let answer = div()
            .id("notice")
            .role(Role::Status)
            .aria_label(self.notice.clone())
            .text_size(side(14.))
            .line_height(side(19.))
            .text_color(color)
            .when(screen.is_low(), |d| d.truncate())
            .child(self.notice.clone());
        (!self.notice.is_empty()).then(|| answer.into_any_element())
    }

    /// The button of a form. It says when the app waits for the server.
    fn phone_go_button(
        &self,
        screen: &Screen,
        id: &'static str,
        name: &'static str,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = if self.loading { t!("Connecting...") } else { name };
        let button = self.phone_wide_button(screen, id, name, None, Kind::Main);
        button.on_click(cx.listener(move |app, _, window, cx| {
            run(app, window, cx);
            cx.notify();
        }))
    }

    /// The fields of a form and its button in one line, for the little room above the keyboard of a phone on its side.
    fn phone_low_line(&self, fields: Vec<Div>, button: Stateful<Div>, look: &Look, screen: &Screen) -> Vec<AnyElement> {
        let line = div().flex().items_end().gap(screen.dp(10.));
        let line = line.children(fields.into_iter().map(|field| field.flex_1()));
        let line = line.child(button.flex_none().mb(screen.dp(1.))).into_any_element();
        self.phone_answer(look, screen).into_iter().chain([line]).collect()
    }

    fn phone_sign_logo(&self, size: f32, screen: &Screen, window: &mut Window, cx: &mut App) -> Div {
        let side = |side: f32| screen.dp(side);
        let logo = img(crate::ui::logo(side(size), window, cx)).size(side(size));
        let name = words(side(22.), 1.35).font_weight(FontWeight::BOLD).child("Kasafin");
        let logo = div().flex().flex_col().items_center().gap(side(8.)).child(logo);
        logo.child(name)
    }

    /// A turning ring and what the app waits for.
    fn phone_waits(&self, text: impl Into<SharedString>, look: &Look, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let ring = Spinner::new().icon(IconName::LoaderCircle).ease(|part| part);
        let ring = ring.with_size(side(18.)).color(look.low());
        div()
            .min_h(side(28.))
            .flex()
            .items_center()
            .gap(side(10.))
            .text_color(look.low())
            .child(div().flex_none().child(ring))
            .child(words(side(14.), 1.35).child(text.into()))
    }

    /// The app signs in with what it has saved.
    fn phone_starting(
        &self,
        name: String,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let stop = self.phone_wide_button(screen, "stop-sign-in", t!("Cancel"), None, Kind::Plain);
        let stop = stop
            .when(look::now().is_plain(), |d| d.bg(look.ink.opacity(0.12)))
            .on_click(cx.listener(|app, _, _, cx| {
                app.stop_sign_in(cx);
            }));
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(side(20.))
            .px(side(16.))
            .child(self.phone_sign_logo(64., screen, window, cx))
            .child(self.phone_waits(t!("Connecting to %{server}", server = name), look, screen))
            .child(stop)
            .into_any_element()
    }

    fn phone_title_of(&self, name: &'static str, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        words(side(16.), 1.35)
            .px(side(16.))
            .pb(side(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(name)
    }

    /// A server or an account.
    fn phone_host(
        &self,
        id: impl Into<ElementId>,
        sign: impl IntoElement,
        [name, detail]: [String; 2],
        look: &Look,
        screen: &Screen,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let label = format!("{name}, {detail}");
        let names = div()
            .flex_1()
            .min_w_0()
            .child(words(side(16.), 1.35).font_weight(FontWeight::SEMIBOLD).child(name))
            .child(words(side(13.), 1.35).text_color(look.low()).child(detail));
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label)
            .h(side(HOST))
            .mx(side(16.))
            .mb(side(10.))
            .px(side(16.))
            .flex()
            .items_center()
            .gap(side(16.))
            .rounded(side(14.))
            .bg(look.ink.opacity(0.07))
            .cursor_pointer()
            .child(div().flex_none().child(sign))
            .child(names)
    }

    /// Accounts that are signed in already, and the servers in the network.
    fn phone_servers(&mut self, look: &Look, screen: &Screen, window: &mut Window, cx: &mut Context<Self>) -> Form {
        let side = |side: f32| screen.dp(side);
        let settings = self.store.get();
        let saved = settings.servers.iter().rev().enumerate().map(|(n, server)| {
            let letter = server
                .user_name
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            let face = div()
                .size(side(40.))
                .rounded_full()
                .bg(rgb(FACES[n % FACES.len()]))
                .text_color(white())
                .text_size(side(20.))
                .line_height(side(40.))
                .text_center()
                .font_weight(FontWeight::SEMIBOLD)
                .child(letter);
            let account = server.clone();
            let words = [server.user_name.clone(), server.name.clone()];
            self.phone_host(("server", n), face, words, look, screen)
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.tv_stop_sign_in(cx);
                    app.login(Some(account.clone()), false, window, cx);
                }))
        });
        let saved: Vec<_> = saved.collect();
        let found = self.found.iter().enumerate().map(|(n, server)| {
            let sign = Icon::new(IconName::Server).size(side(24.));
            let arrow = Icon::new(IconName::ChevronRight).size(side(20.));
            let words = [server.name.clone(), server.address.clone()];
            let host = words.clone();
            self.phone_host(("found", n), sign, words, look, screen)
                .child(div().flex_none().opacity(0.6).child(arrow))
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.tv_stop_sign_in(cx);
                    app.notice.clear();
                    app.phone.sign_in.is_typed = false;
                    let address = app.address.read(cx).value();
                    app.phone.sign_in.kept.get_or_insert(address);
                    app.phone_open_ways(host.clone(), None, window, cx);
                }))
        });
        let found: Vec<_> = found.collect();
        let has_saved = !saved.is_empty();
        let more = if found.is_empty() {
            t!("Looking for servers in your network")
        } else {
            t!("Looking for more")
        };
        let more = self.phone_waits(more, look, screen).px(side(16.));
        let has_halves = screen.has_halves();
        let above = match (has_halves, has_saved) {
            (true, _) => 24.,
            (false, true) => 28.,
            (false, false) => 44.,
        };
        let logo = self.phone_sign_logo(if has_saved { 48. } else { 64. }, screen, window, cx);
        let open = self.phone_wide_button(screen, "enter-address", t!("Enter an address"), None, Kind::Plain);
        let open = open
            .when(look::now().is_plain(), |d| d.bg(look.ink.opacity(0.12)))
            .on_click(cx.listener(|app, _, window, cx| {
                app.tv_stop_sign_in(cx);
                app.notice.clear();
                app.phone.sign_in.step = Step::Address;
                if let Some(address) = app.phone.sign_in.kept.take() {
                    app.address.update(cx, |field, cx| field.set_value(address, window, cx));
                }
                app.address.read(cx).focus_handle(cx).focus(window, cx);
                cx.notify();
            }));
        let answer = self.phone_answer(look, screen);
        let foot: Vec<_> = answer.into_iter().chain([open.into_any_element()]).collect();
        let lists = div()
            .pt(side(if has_halves { 24. } else { 34. }))
            .when(has_saved, |d| {
                let title = self.phone_title_of(t!("Go on as"), screen);
                d.child(title).children(saved).child(div().h(side(18.)))
            })
            .when(!found.is_empty(), |d| {
                let title = self.phone_title_of(t!("Servers in your network"), screen);
                d.child(title).children(found)
            })
            .child(more);
        let logo = div().pt(side(above)).child(logo);
        if has_halves {
            let foot = div()
                .pt(side(28.))
                .px(side(16.))
                .flex()
                .flex_col()
                .gap(side(10.))
                .children(foot);
            return Form {
                title: "",
                left: logo.child(foot),
                right: Some(lists),
                foot: Vec::new(),
            };
        }
        Form {
            title: "",
            left: logo,
            right: Some(lists),
            foot,
        }
    }

    fn phone_address(&self, look: &Look, screen: &Screen, window: &Window, cx: &mut Context<Self>) -> Form {
        let side = |side: f32| screen.dp(side);
        let empty = self.phone_empty_button(screen, &self.address, cx);
        let field = self.phone_field((&t!("Address").into(), &self.address), empty, look, screen, window, cx);
        let connect = self.phone_go_button(screen, "connect", t!("Connect"), Self::phone_connect, cx);
        if screen.is_low() {
            return Form {
                title: t!("Server"),
                left: div(),
                right: None,
                foot: self.phone_low_line(vec![field], connect, look, screen),
            };
        }
        let hint = div()
            .pt(side(8.))
            .text_size(side(13.))
            .line_height(side(17.5))
            .text_color(look.low())
            .child(t!("The one that you use in a browser."));
        let answer = self.phone_answer(look, screen).into_iter();
        Form {
            title: t!("Server"),
            left: div().p(side(16.)).child(field).child(hint),
            right: None,
            foot: answer.chain([connect.w_full().into_any_element()]).collect(),
        }
    }

    /// The server that the user signs in to.
    fn phone_who(&self, look: &Look, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let [name, address] = self.phone.sign_in.host.clone();
        let sign = div()
            .flex_none()
            .size(side(44.))
            .rounded(side(12.))
            .bg(look.ink.opacity(0.1))
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(IconName::Server).size(side(22.)));
        let names = div()
            .flex_1()
            .min_w_0()
            .child(words(side(16.), 1.35).font_weight(FontWeight::SEMIBOLD).child(name))
            .child(words(side(13.), 1.35).text_color(look.low()).child(address));
        let who = div().px(side(16.)).pt(side(4.)).pb(side(18.));
        who.flex().items_center().gap(side(14.)).child(sign).child(names)
    }

    fn phone_ways(&self, look: &Look, screen: &Screen, window: &Window, cx: &mut Context<Self>) -> Form {
        let side = |side: f32| screen.dp(side);
        let title = t!("Sign in");
        let eye = self.phone_eye_button(screen, "eye", &self.password, window, cx);
        let fields = vec![
            self.phone_field((&t!("Name").into(), &self.username), None, look, screen, window, cx),
            self.phone_field(
                (&t!("Password").into(), &self.password),
                Some(eye),
                look,
                screen,
                window,
                cx,
            ),
        ];
        let sign_in = |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| app.login(None, false, window, cx);
        let button = self.phone_go_button(screen, "login", title, sign_in, cx);
        if screen.is_low() {
            return Form {
                title,
                left: div(),
                right: None,
                foot: self.phone_low_line(fields, button, look, screen),
            };
        }
        let answer = self.phone_answer(look, screen).into_iter();
        let button: Vec<_> = answer.chain([button.w_full().into_any_element()]).collect();
        let form = div().px(side(16.)).flex().flex_col().gap(side(14.)).children(fields);
        let who = self.phone_who(look, screen);
        if screen.keyboard > px(0.) {
            return Form {
                title,
                left: div().child(who).child(form),
                right: None,
                foot: button,
            };
        }
        let ways = self.phone_other_ways(screen, cx);
        let form = form.children(button);
        let (left, right) = if screen.has_halves() {
            // Below the name of the server the button would not have enough room.
            (div().pt(side(4.)).child(form), div().child(who).child(ways))
        } else {
            let rule = self.phone_rule(screen, look.rule()).mt(side(22.));
            (div().child(who).child(form), div().child(rule).child(ways))
        };
        Form {
            title,
            left,
            right: Some(right),
            foot: Vec::new(),
        }
    }

    /// The ways to sign in without the password.
    fn phone_other_ways(&self, screen: &Screen, cx: &mut Context<Self>) -> Div {
        let quick = Entry::new(IconName::KeyRound, t!("Quick Connect"), |app: &mut Self, window, cx| {
            app.quick_browser = false;
            app.login(None, true, window, cx);
        });
        let about = if screen.is_tablet() {
            t!("Approve this tablet on a device that is signed in")
        } else {
            t!("Approve this phone on a device that is signed in")
        };
        let mut ways = vec![quick.second(about).wraps()];
        if has_browser() {
            let browser = Entry::new(
                IconName::Globe,
                t!("Sign in with the browser"),
                |app: &mut Self, window, cx| {
                    app.quick_browser = true;
                    app.login(None, true, window, cx);
                },
            );
            ways.push(browser.second(t!("With the password that the browser knows")).wraps());
        }
        let forgot = Entry::new(
            IconName::LifeBuoy,
            t!("Forgot password"),
            |app: &mut Self, window, cx| {
                app.forgot_password(window, cx);
            },
        );
        ways.push(forgot.second(t!("The server makes a file with a PIN")).wraps());
        let ways = ways.into_iter().enumerate();
        let ways = ways.map(|(n, way)| self.phone_entry(screen, ("way", n), way.end(End::Arrow), [WAY, 16.], cx));
        div().children(ways.collect::<Vec<_>>())
    }

    /// The code for Quick Connect or for the browser.
    fn phone_code(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Form {
        let side = |side: f32| screen.dp(side);
        let code = self.quick_code.clone().unwrap_or_default();
        let (title, text) = if self.quick_browser {
            let text = t!("Sign in there and approve this code. Then come back, the app goes on by itself.");
            (t!("Browser"), text)
        } else {
            let text = t!("Enter this code on a device that is signed in, under Profile.");
            (t!("Quick Connect"), text)
        };
        let has_halves = screen.has_halves();
        let text = div()
            .px(side(24.))
            .pt(side(if has_halves { 0. } else { 26. }))
            .text_size(side(15.))
            .line_height(side(21.75))
            .text_color(look.soft(0.72))
            .when(!has_halves, |d| d.text_center())
            .child(text);
        let state = if code.is_empty() {
            t!("Connecting...")
        } else {
            t!("Waiting for the approval")
        };
        let label = t!("Code: %{code}", code = code);
        let digits = code.chars().map(|digit| div().child(digit.to_string()));
        let digits = div()
            .id("code")
            .role(Role::Status)
            .aria_label(label)
            .h(side(70.))
            .my(side(26.))
            .flex()
            .justify_center()
            .gap(side(9.))
            .text_size(side(52.))
            .line_height(side(70.))
            .font_weight(FontWeight::BOLD)
            .children(digits);
        let cancel = self.phone_wide_button(screen, "cancel-quick", t!("Cancel"), None, Kind::Plain);
        let cancel = cancel
            .when(look::now().is_plain(), |d| d.bg(look.ink.opacity(0.12)))
            .on_click(cx.listener(|app, _, window, cx| {
                app.phone_leaves_sign_in(window, cx);
            }));
        let url = self.quick_url.clone().filter(|_| self.quick_browser && has_browser());
        let browser = url.map(|url| {
            let icon = Icon::new(IconName::ExternalLink).size(side(19.));
            let name = t!("Open the browser again");
            let open = self.phone_wide_button(screen, "quick-browser", name, Some(icon), Kind::Main);
            open.on_click(cx.listener(move |app, _, _, cx| app.open_link(&url, cx)))
                .into_any_element()
        });
        let answer = self.phone_answer(look, screen).into_iter();
        let foot: Vec<_> = answer.chain(browser).chain([cancel.into_any_element()]).collect();
        let waits = div()
            .flex()
            .justify_center()
            .child(self.phone_waits(state, look, screen));
        let left = div().child(self.phone_who(look, screen)).child(text);
        let code = div().child(digits).child(waits);
        if has_halves {
            let foot = div()
                .pt(side(20.))
                .px(side(16.))
                .flex()
                .flex_col()
                .gap(side(10.))
                .children(foot);
            return Form {
                title,
                left,
                right: Some(code.child(foot)),
                foot: Vec::new(),
            };
        }
        Form {
            title,
            left,
            right: Some(code),
            foot,
        }
    }

    /// The server has written a PIN into a file.
    fn phone_pin(&self, file: String, look: &Look, screen: &Screen, window: &Window, cx: &mut Context<Self>) -> Form {
        let side = |side: f32| screen.dp(side);
        let title = t!("New password");
        let empty = self.phone_empty_button(screen, &self.password, cx);
        let field = self.phone_field((&t!("PIN").into(), &self.password), empty, look, screen, window, cx);
        let button = self.phone_go_button(screen, "redeem", t!("Reset password"), Self::redeem_pin, cx);
        if screen.is_low() {
            return Form {
                title,
                left: div(),
                right: None,
                foot: self.phone_low_line(vec![field], button, look, screen),
            };
        }
        let text = |color: Hsla| {
            let text = div().text_size(side(15.)).line_height(side(21.)).text_color(color);
            text.pb(side(8.))
        };
        let who = self.phone_who(look, screen);
        let words = div()
            .px(side(16.))
            .child(text(look.soft(0.72)).child(t!("Enter the PIN from this file on the server:")))
            .child(text(look.ink).pb(side(16.)).child(file));
        let field = div().px(side(16.)).child(field);
        let answer = self.phone_answer(look, screen).into_iter();
        let foot: Vec<_> = answer.chain([button.w_full().into_any_element()]).collect();
        if screen.has_halves() {
            let foot = div().p(side(16.)).flex().flex_col().gap(side(10.)).children(foot);
            return Form {
                title,
                left: div().child(who).child(words),
                right: Some(field.child(foot.px_0())),
                foot: Vec::new(),
            };
        }
        Form {
            title,
            left: div().child(who).child(words).child(field),
            right: None,
            foot,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Step, before};

    #[test]
    fn back_goes_one_step_at_a_time() {
        assert_eq!(before(Step::Ways, true), Some(Step::Address));
        assert_eq!(before(Step::Ways, false), Some(Step::Servers));
        assert_eq!(before(Step::Address, true), Some(Step::Servers));
        // From here the app goes to the background.
        assert_eq!(before(Step::Servers, true), None);
    }
}
