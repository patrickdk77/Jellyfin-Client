//! Which language the app speaks, and dates in it.
use super::*;
use jiff::civil::Date;

/// Takes the language of the settings, or the one of the device. Returns whether the app had another one before.
pub(super) fn choose(ui: &Ui, cx: &mut App) -> bool {
    #[cfg(target_os = "android")]
    let device = mobile::languages();
    #[cfg(not(target_os = "android"))]
    let device = jfc_text::device_languages();
    let is_new = jfc_text::set_language(&ui.language, device);
    // The menus of gpui-component open to the side that the device reads to, and this is about the app.
    gpui_kit::base::LayoutDirection::from_locale(&jfc_text::language()).set_global(cx);
    is_new
}

impl Desktop {
    /// The texts of a page, the names of days for example, come with its content, so all pages load again.
    pub(super) fn follow_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !choose(&self.store.get().ui, cx) {
            return;
        }
        for visited in self.history.iter_mut().chain(self.phone.visited()) {
            visited.view = None;
        }
        self.search.update(cx, |field, cx| {
            field.set_placeholder(t!("Search movies, shows, music"), window, cx);
        });
        #[cfg(not(mobile))]
        {
            self.tray = None;
        }
        #[cfg(windows)]
        if let Some(Some(taskbar)) = &mut self.taskbar {
            taskbar.shown = None;
        }
        self.refresh(cx);
        cx.notify();
    }
}

/// The date in this format of `strftime`, with the names of months and days in the language of the app.
pub(super) fn date(date: Date, format: &str) -> String {
    let months = t!("January, February, March, April, May, June, July, August, September, October, November, December");
    let short_months = t!("Jan, Feb, Mar, Apr, May, Jun, Jul, Aug, Sep, Oct, Nov, Dec");
    let short_days = t!("Mon, Tue, Wed, Thu, Fri, Sat, Sun");
    let month = date.month() as usize - 1;
    let day = date.weekday().to_monday_zero_offset() as usize;
    let name = |names: &'static str, n: usize| names.split(", ").nth(n).unwrap_or_default();
    let format = format
        .replace("%B", name(months, month))
        .replace("%b", name(short_months, month))
        .replace("%a", name(short_days, day));
    date.strftime(&format).to_string()
}

/// Words that the server sends and the app shows: states, what a person did, and its reasons for transcoding.
const SERVER_WORDS: &[&str] = texts!(&[
    "Active",
    "Aborted",
    "Actor",
    "AlbumArtist",
    "Anamorphic video not supported",
    "Arranger",
    "Artist",
    "Audio bit depth not supported",
    "Audio bitrate not supported",
    "Audio channels not supported",
    "Audio codec not supported",
    "Audio is external",
    "Audio profile not supported",
    "Audio sample rate not supported",
    "Audio",
    "Author",
    "Cancelled",
    "Cancelling",
    "Colorist",
    "Completed",
    "Composer",
    "Conductor",
    "ConflictedNotOk",
    "ConflictedOk",
    "Container bitrate exceeds limit",
    "Container not supported",
    "Continuing",
    "CoverArtist",
    "Creator",
    "Deleted",
    "Direct play error",
    "Director",
    "Disabled",
    "Editor",
    "Ended",
    "Engineer",
    "Error",
    "Failed",
    "GuestStar",
    "Idle",
    "Illustrator",
    "InProgress",
    "Inker",
    "Interlaced video not supported",
    "Letterer",
    "Lyricist",
    "Mixer",
    "Narrator",
    "New",
    "Penciller",
    "Producer",
    "Ref frames not supported",
    "Remixer",
    "Restart",
    "Running",
    "Secondary audio not supported",
    "Stream count exceeds limit",
    "Subtitle codec not supported",
    "Subtitle",
    "Translator",
    "Unknown audio stream info",
    "Unknown video stream info",
    "Unknown",
    "Unreleased",
    "Video bit depth not supported",
    "Video bitrate not supported",
    "Video codec not supported",
    "Video codec tag not supported",
    "Video framerate not supported",
    "Video level not supported",
    "Video profile not supported",
    "Video range type not supported",
    "Video resolution not supported",
    "Video",
    "Writer",
]);

pub(super) fn server_word(word: &str) -> String {
    let known = SERVER_WORDS.iter().find(|known| **known == word);
    known.map_or(word, |known| t(known)).to_owned()
}
