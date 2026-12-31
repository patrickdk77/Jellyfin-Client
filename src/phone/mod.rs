//! What a phone and a tablet draw in their own way, and what a finger does there. `docs/architecture.md` has the rules.

mod account;
mod admin;
mod bars;
mod card;
mod choices;
#[cfg(not(target_os = "android"))]
mod device;
mod dialog;
mod downloads;
mod edit;
mod episodes;
mod facts;
mod field;
mod filters;
mod form;
mod frame;
mod guide;
mod home;
mod letters;
mod libraries;
mod library;
mod lines;
mod live;
mod menu;
mod metadata;
mod music;
mod names;
mod parts;
mod photos;
mod player;
mod playlists;
mod plugins;
mod profile;
mod program;
mod reader;
mod remote;
mod rows;
mod schedule;
mod search;
mod server;
mod settings;
mod sheet;
mod sign_in;
mod small;
mod song;
mod takes;
mod themes;
mod title;
mod touch;
mod tracks;

#[cfg(target_os = "android")]
use crate::android as device;

pub(super) use admin::shows_now;
pub(super) use frame::{Frame, PhonePage};
pub(super) use home::Spot;
pub(super) use photos::Viewer;
pub(super) use player::Controls;
pub(super) use reader::{Reading, with_names};
pub(super) use settings::Opened;
pub(super) use title::Kept;

use super::*;

/// A phone or a tablet, and not a TV.
pub(super) fn is_phone() -> bool {
    cfg!(mobile) && !is_tv()
}

/// The narrower side of a screen that has the sizes of a tablet, in dp.
const TABLET: f32 = 600.;
/// From this width on the places stand at the left side and not at the bottom, in dp.
const RAIL: f32 = 600.;
/// With less height above the keyboard there is only room for one line, in dp.
const LOW: f32 = 220.;
/// The five buttons on the picture need this width. In a narrower window everything gets smaller.
const LEAST: f32 = 288.;

/// The window and the sizes that belong to it. A dp is a pixel of the design, whatever the scale in the settings is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Screen {
    size: Size<Pixels>,
    /// What the camera, the round corners and the bars of the system need.
    safe: Edges<Pixels>,
    /// How much of the lower edge an open keyboard covers.
    keyboard: Pixels,
    /// How high the bars are that stand above the places, like the one of a song.
    over: Pixels,
    /// How many pixels a dp has.
    unit: f32,
    rem: Pixels,
}

impl Screen {
    pub(super) fn of(window: &Window) -> Self {
        let (size, insets) = (window.viewport_size(), window.insets());
        Self {
            keyboard: insets.ime.bottom,
            ..Self::new(size, insets.safe_area, window.rem_size())
        }
    }

    fn new(size: Size<Pixels>, safe: Edges<Pixels>, rem: Pixels) -> Self {
        let unit = (rem / px(16.)).min(size.width / px(LEAST)).max(0.1);
        Self {
            size,
            safe,
            keyboard: px(0.),
            over: px(0.),
            unit,
            rem,
        }
    }

    fn dp(&self, size: f32) -> Pixels {
        px(size * self.unit)
    }

    pub(super) fn is_upright(&self) -> bool {
        self.size.height > self.size.width
    }

    pub(super) fn is_tablet(&self) -> bool {
        self.size.width.min(self.size.height) >= self.dp(TABLET)
    }

    /// The size for a phone or the one for a tablet.
    fn pick(&self, phone: f32, tablet: f32) -> Pixels {
        self.dp(if self.is_tablet() { tablet } else { phone })
    }

    /// Whether a sheet stands at the right side. On an upright phone it is as wide as the screen.
    fn has_sheet_beside(&self) -> bool {
        !self.is_upright() || self.is_tablet()
    }

    /// How far a sheet at the right side is from the edge.
    fn sheet_edge(&self) -> Pixels {
        self.pick(12., 24.).max(self.safe.right)
    }

    fn sheet_width(&self) -> Pixels {
        if self.has_sheet_beside() {
            self.pick(340., 400.).min(self.size.width - self.sheet_edge())
        } else {
            self.size.width
        }
    }

    /// Whether the places stand at the left side, on a phone on its side and on a tablet.
    pub(super) fn has_rail(&self) -> bool {
        self.size.width >= self.dp(RAIL)
    }

    /// Whether the keyboard leaves almost nothing of the page, as on a phone on its side.
    fn is_low(&self) -> bool {
        self.size.height - self.safe.top - self.keyboard < self.dp(LOW)
    }

    /// The camera can be at the left or at the right. Both sides are the same, so that the middle is in the middle.
    fn side(&self) -> Pixels {
        self.safe.left.max(self.safe.right)
    }
}

/// How wide the page is. On a phone it stands next to the rail and keeps away from the edges that the system needs.
pub(super) fn page_width(window: &Window) -> Pixels {
    if is_phone() {
        Screen::of(window).page().size.width
    } else {
        window.viewport_size().width
    }
}

#[cfg(test)]
mod tests {
    use crate::{AssetSource, ClientAssets};
    use gpui_kit::assets::IconName;

    /// An icon that the app does not carry leaves an empty place, and nothing else says so.
    #[test]
    fn the_app_has_every_icon_of_these_pages() {
        let files = [
            include_str!("menu.rs"),
            include_str!("music.rs"),
            include_str!("photos.rs"),
            include_str!("plugins.rs"),
            include_str!("reader.rs"),
            include_str!("song.rs"),
        ];
        let mut count = 0;
        for part in files.iter().flat_map(|file| file.split("IconName::").skip(1)) {
            let name = part.split(|letter: char| !letter.is_ascii_alphanumeric()).next();
            let icon = IconName::ALL.iter().find(|icon| Some(&*format!("{icon:?}")) == name);
            if let Some(icon) = icon {
                assert!(ClientAssets.load(&icon.path()).unwrap().is_some(), "{icon:?}");
                count += 1;
            }
        }
        assert!(count > 60, "{count}");
    }
}
