//! The account: the profile, what plays elsewhere, everything that belongs to the app, and the way out.

use super::{
    PhonePage, Screen,
    parts::{End, Entry, Look, words},
};
use crate::{Desktop, look};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_text::{t, texts};
use std::sync::atomic::Ordering;

/// The height of a line, and of one with a second line, in dp.
const LINE: f32 = 54.;
const TALL: f32 = 60.;
const FACE: u32 = 0x3f5f80;

/// A line of the page.
struct AccountLine {
    name: &'static str,
    second: &'static str,
    icon: IconName,
    /// The name that `Desktop::shortcut` has for it.
    shortcut: &'static str,
    /// It opens something, and the user comes back from there.
    opens: bool,
    /// A rule above it.
    is_apart: bool,
}

const fn line(name: &'static str, icon: IconName, shortcut: &'static str) -> AccountLine {
    AccountLine {
        name,
        second: "",
        icon,
        shortcut,
        opens: true,
        is_apart: false,
    }
}

/// Everything on the page below the profile.
const LINES: [AccountLine; 9] = [
    AccountLine {
        second: texts!("Control another device"),
        ..line(texts!("Play on"), IconName::Cast, "Play on")
    },
    AccountLine {
        second: texts!("Watch together with others"),
        ..line("SyncPlay", IconName::Users, "SyncPlay")
    },
    AccountLine {
        is_apart: true,
        ..line(texts!("Settings"), IconName::Settings, "Settings")
    },
    line(texts!("Themes"), IconName::Palette, "Themes"),
    line(texts!("Plugins"), IconName::Puzzle, "Plugins"),
    line(texts!("Administration"), IconName::ServerCog, "Admin Panel"),
    AccountLine {
        opens: false,
        is_apart: true,
        ..line(
            texts!("Change server or user"),
            IconName::ArrowLeftRight,
            "Select Server",
        )
    },
    AccountLine {
        opens: false,
        ..line(texts!("Sign out"), IconName::LogOut, "Sign Out")
    },
    AccountLine {
        opens: false,
        ..line(texts!("Exit"), IconName::Power, "Exit Application")
    },
];

/// Whether a line does something without the server.
fn works_without_server(shortcut: &str) -> bool {
    matches!(shortcut, "Settings" | "Select Server" | "Sign Out" | "Exit Application")
}

impl Desktop {
    /// The picture of the user, or the first letter of the name.
    pub(super) fn phone_face(&self, side: Pixels) -> Div {
        let settings = self.store.get();
        let name = settings.active().map(|server| server.user_name.as_str());
        let letter = name.and_then(|name| name.chars().next()).unwrap_or('?');
        let face = div()
            .flex_none()
            .size(side)
            .rounded_full()
            .overflow_hidden()
            .text_color(white())
            .map(|d| look::faced(d, FACE))
            .text_size(side * 0.5)
            .line_height(side)
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .items_center()
            .justify_center();
        match self.avatar.clone().and_then(|url| self.artwork(url)) {
            Some(image) => face.child(img(image).size_full().rounded_full().object_fit(ObjectFit::Cover)),
            None => face.child(letter.to_uppercase().to_string()),
        }
    }

    /// Whether the user has this line.
    fn phone_has_line(&self, line: &AccountLine) -> bool {
        match line.shortcut {
            shortcut if self.is_away() => works_without_server(shortcut),
            "SyncPlay" => self.policy.sync_play_access != "None",
            "Admin Panel" => self.policy.is_administrator,
            _ => true,
        }
    }

    /// What `shortcut` does in another way on a phone. Says whether it was one of these.
    pub(crate) fn phone_shortcut(&mut self, label: &str, cx: &mut Context<Self>) -> bool {
        if !self.is_on_phone() {
            return false;
        }
        match label {
            "Play on" => self.phone_open_devices(cx),
            "SyncPlay" => self.phone_open_groups(cx),
            _ => return false,
        }
        true
    }

    pub(super) fn phone_account(&mut self, screen: &Screen, cx: &mut Context<Self>) -> PhonePage {
        let look = self.phone_look();
        let side = |side: f32| screen.dp(side);
        let mut view = div()
            .id(("account", self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(screen.safe.top)
            .pb(screen.end())
            .child(self.phone_profile(&look, screen, cx));
        let has_columns = screen.has_columns();
        let group = || {
            let group = div().px(side(screen.margin() - 16.));
            group.when(has_columns, |d| d.grid().grid_cols(2))
        };
        let mut lines = group();
        let shown = LINES.iter().enumerate().filter(|(_, line)| self.phone_has_line(line));
        for (n, line) in shown {
            if line.is_apart {
                let done = std::mem::replace(&mut lines, group());
                view = view.child(done).child(self.phone_rule(screen, look.rule()));
            }
            let height = if line.second.is_empty() { LINE } else { TALL };
            let shortcut = line.shortcut;
            let entry = Entry::new(
                line.icon,
                t(line.name),
                move |app: &mut Self, window, cx| match shortcut {
                    "Sign Out" => app.ask_to_sign_out(),
                    _ => app.shortcut(shortcut, window, cx),
                },
            );
            let end = if line.opens && !has_columns {
                End::Arrow
            } else {
                End::Nothing
            };
            let entry = entry.second(t(line.second)).end(end);
            lines = lines.child(self.phone_entry(screen, ("entry", n), entry, [height, 16.], cx));
        }
        PhonePage {
            line: None,
            content: view.child(lines).into_any_element(),
        }
    }

    /// The first line, which opens the profile.
    fn phone_profile(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let settings = self.store.get();
        let active = settings.active();
        let user = active.map(|server| server.user_name.clone()).unwrap_or_default();
        let server = active.map(|server| server.name.clone()).unwrap_or_default();
        let arrow = Icon::new(IconName::ChevronRight).size(side(20.));
        div()
            .id("profile")
            .role(Role::Button)
            .aria_label(format!("{}, {user}", t!("Profile")))
            .px(side(screen.margin()))
            .pt(side(8.))
            .pb(side(12.))
            .flex()
            .items_center()
            .gap(side(16.))
            .cursor_pointer()
            .child(self.phone_face(side(56.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(words(side(20.), 1.35).font_weight(FontWeight::SEMIBOLD).child(user))
                    .child(words(side(13.), 1.35).text_color(look.low()).child(server)),
            )
            .child(div().flex_none().opacity(0.55).child(arrow))
            .on_click(cx.listener(|app, _, window, cx| app.shortcut("Profile", window, cx)))
    }

    /// Whether the server has Live TV for this user. Somebody can have taken it out of "My Media".
    pub(super) fn phone_has_live(&self) -> bool {
        let shown = self.libraries.iter().map(|(.., kind)| kind);
        let mut all = shown.chain(self.home.libraries.iter().map(|library| &library.kind));
        self.policy.enable_live_tv_access && all.any(|kind| kind == "livetv")
    }
}

#[cfg(test)]
mod tests {
    use super::{LINES, works_without_server};
    use crate::{phone::frame::Place, ui::SHORTCUTS};

    #[test]
    fn a_phone_has_the_same_as_a_desktop_without_the_server() {
        let places = Place::shown(true, true).into_iter().map(|place| place.face_now(true).0);
        let lines = LINES.iter().map(|line| line.shortcut);
        let lines: Vec<_> = lines.filter(|shortcut| works_without_server(shortcut)).collect();
        let all: Vec<_> = places.chain(lines.iter().copied()).collect();
        // What the desktop has there, and the end of its menu.
        let desktop = crate::offline::SHORTCUTS.iter().map(|(label, ..)| *label);
        for label in desktop.chain(["Select Server", "Sign Out", "Exit Application"]) {
            assert!(all.contains(&label), "{label}");
        }
        assert_eq!(lines.len(), 4);
    }

    /// Everything that the header of the desktop and the menu behind the picture of the user have, and where a phone
    /// has it.
    #[test]
    fn nothing_of_the_header_is_lost_on_a_phone() {
        let menu = [
            "Profile",
            "SyncPlay",
            "Live TV",
            "Admin Panel",
            "Select Server",
            "Sign Out",
            "Exit Application",
        ];
        let places = Place::ALL.map(|place| place.face().0);
        for label in SHORTCUTS.iter().map(|(label, ..)| *label).chain(menu) {
            let has_line = LINES.iter().any(|line| line.shortcut == label);
            let is_there = match label {
                // The first line of the page, two lines of "Libraries", and one line for both settings.
                "Profile" | "Favorites" | "Playlists" => true,
                "Client Settings" => LINES.iter().any(|line| line.shortcut == "Settings"),
                // A phone has no windows.
                "Fullscreen" => continue,
                _ => has_line || places.contains(&label),
            };
            assert!(is_there, "{label}");
        }
    }
}
