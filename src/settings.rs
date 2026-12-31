//! The settings that have a list of values. The desktop and a TV show the same ones, each in its own form.
use super::*;
use jfc_core::{
    quality::Quality,
    skip::SkipMode,
    store::{ChannelOrder, EpisodeArtwork, Normalization, OriginalTitle, Screensaver, SubtitleMode},
};
use std::{borrow::Cow, rc::Rc};

type Change = dyn Fn(&mut Settings);

/// The pages of a phone have their own sizes and forms, so these do nothing there. The profile keeps their values for
/// the desktop.
pub(super) const NOT_ON_PHONES: [&str; 6] = [
    "Cards per row",
    "Movie and show layout",
    "Episode layout",
    "Actions",
    "Playback time",
    "End time position",
];

pub(super) struct Choice {
    pub(super) name: String,
    pub(super) is_on: bool,
    pub(super) change: Rc<Change>,
}

pub(super) struct Setting {
    pub(super) name: &'static str,
    /// What it does.
    pub(super) about: &'static str,
    /// The name of the choice that is on.
    pub(super) value: Option<String>,
    /// Makes the choices. A page has many settings and shows the choices of one of them.
    pub(super) choices: Rc<dyn Fn() -> Vec<Choice>>,
}

/// Settings below a title.
pub(super) struct Group {
    pub(super) title: Option<&'static str>,
    pub(super) settings: Vec<Setting>,
}

/// What the values depend on.
pub(super) struct Known<'a> {
    pub(super) settings: &'a Settings,
    pub(super) audio_devices: &'a [AudioDevice],
    /// The monitors for fullscreen, by name.
    pub(super) monitors: Vec<(String, String)>,
    pub(super) libraries: &'a [browse::Library],
    /// The disks where downloads can be besides the device itself.
    pub(super) places: &'a [(String, String)],
    /// The downloads are on the way to another place.
    pub(super) is_moving: bool,
}

impl Setting {
    fn new<T: Clone + PartialEq + 'static, N: Into<String>>(
        name: &'static str,
        about: &'static str,
        choices: impl IntoIterator<Item = (T, N)> + Clone + 'static,
        current: T,
        select: impl Fn(&mut Settings, T) + Copy + 'static,
    ) -> Self {
        let mut all = choices.clone().into_iter();
        let value = all.find(|(value, _)| *value == current).map(|(_, name)| name.into());
        let choice = move |(value, name): (T, N)| Choice {
            name: name.into(),
            is_on: value == current,
            change: Rc::new(move |settings: &mut Settings| select(settings, value.clone())),
        };
        Self {
            name,
            about,
            value,
            choices: Rc::new(move || choices.clone().into_iter().map(&choice).collect()),
        }
    }

    fn switch(
        name: &'static str,
        about: &'static str,
        is_on: bool,
        select: impl Fn(&mut Settings, bool) + Copy + 'static,
    ) -> Self {
        Self::new(name, about, [(true, t!("On")), (false, t!("Off"))], is_on, select)
    }

    /// What the user gets by pressing the button of a switch.
    pub(super) fn other(&self) -> Option<Rc<Change>> {
        let is_name = |name: &str| name == t!("On") || name == t!("Off");
        if !self.value.as_deref().is_some_and(is_name) {
            return None;
        }
        let choices = (self.choices)();
        let is_switch = choices.len() == 2 && choices.iter().all(|choice| is_name(&choice.name));
        let other = choices.into_iter().find(|choice| !choice.is_on);
        other.filter(|_| is_switch).map(|choice| choice.change)
    }
}

fn group(title: Option<&'static str>, settings: Vec<Setting>) -> Group {
    Group { title, settings }
}

/// The settings of a section in the order of the desktop. What has no list of values is not among them.
pub(super) fn of(section: SettingsSection, known: &Known) -> Vec<Group> {
    match section {
        SettingsSection::Home => vec![group(Some(texts!("Next Up")), next_up(known.settings))],
        SettingsSection::Details => vec![group(None, details(known.settings))],
        SettingsSection::Media => vec![group(None, media(known.settings))],
        SettingsSection::Display => display(known),
        SettingsSection::Playback => playback(known),
        SettingsSection::Downloads => vec![group(None, downloads(known))],
        _ => Vec::new(),
    }
}

/// The language of the app. A TV has it as the first line.
pub(super) fn app_language(settings: &Settings) -> Setting {
    let automatic = (String::new(), t!("Automatic"));
    Setting::new(
        texts!("Language"),
        t!("Automatic takes the language of this device."),
        std::iter::once(automatic).chain(jfc_text::languages()),
        settings.ui.language.clone(),
        |s, language| s.ui.language = language,
    )
}

/// The formats for a date. The usual one of the language is the first.
fn date_formats(current: &str) -> (Vec<(String, String)>, String) {
    let example = jiff::civil::date(2026, 4, 17);
    let usual = t!("%m/%d/%Y");
    let others = browse::DATE_FORMATS.iter().filter(|format| **format != usual);
    let formats = std::iter::once((String::new(), usual)).chain(others.map(|format| ((*format).to_owned(), *format)));
    let formats = formats.map(|(value, format)| (value, language::date(example, format)));
    let current = if current == usual { "" } else { current };
    (formats.collect(), current.to_owned())
}

fn next_up(settings: &Settings) -> Vec<Setting> {
    vec![
        Setting::new(
            texts!("Keep shows you stopped watching"),
            t!("A show leaves Next Up when you have not watched it for this long."),
            [0, 30, 90, 180, 365, 730].map(|days| {
                let name = match days {
                    0 => t!("Always").to_owned(),
                    365.. => plural!("%{count} year", "%{count} years", count = days / 365),
                    _ => plural!("%{count} day", "%{count} days", count = days),
                };
                (days, name)
            }),
            settings.ui.max_days_for_next_up,
            |s, days| s.ui.max_days_for_next_up = days,
        ),
        Setting::switch(
            texts!("Include shows you watch again"),
            t!("Next Up also has the next episode of a show that you have finished before."),
            settings.ui.rewatching_in_next_up,
            |s, on| s.ui.rewatching_in_next_up = on,
        ),
    ]
}

/// The disks of an Android device, and the device itself.
fn place(known: &Known) -> Setting {
    let Known { settings, places, .. } = known;
    let folder = settings.playback.download_folder.clone();
    let own = downloads::by_device([t!("This computer"), t!("This phone"), t!("This TV")]);
    let mut choices = vec![(String::new(), own.to_owned())];
    choices.extend(
        places
            .iter()
            .map(|(dir, name)| (format!("{dir}/downloads"), name.clone())),
    );
    if !choices.iter().any(|(dir, _)| *dir == folder) {
        choices.push((folder.clone(), t!("Not connected").to_owned()));
    }
    let about = if known.is_moving {
        choices.retain(|(dir, _)| *dir == folder);
        t!("Your downloads are on the way. You can choose another place when they are there.")
    } else {
        t!("Your downloads move along when you choose another place.")
    };
    Setting::new(texts!("Place"), about, choices, folder, offline::choose_folder)
}

fn downloads(known: &Known) -> Vec<Setting> {
    let settings = known.settings;
    const GB: u64 = 1_000_000_000;
    let limits = [10, 25, 50, 100, 250].map(|size| (Some(size * GB), t!("%{size} GB", size = size)));
    let limits: Vec<_> = std::iter::once((None, t!("No limit").to_owned()))
        .chain(limits)
        .collect();
    let steps = Quality::all().map(|quality| (Some(quality), quality.label()));
    let qualities: Vec<_> = std::iter::once((None, t!("Original", context = "quality").to_owned()))
        .chain(steps)
        .collect();
    let has_place = !known.places.is_empty() || (cfg!(mobile) && !settings.playback.download_folder.is_empty());
    let mut list: Vec<_> = has_place.then(|| place(known)).into_iter().collect();
    list.extend([
        Setting::new(
            texts!("Use at most"),
            downloads::by_device([
                t!("1 GB always stays free on the disk."),
                t!("1 GB always stays free on the phone."),
                t!("1 GB always stays free on the disk."),
            ]),
            limits,
            settings.playback.download_limit,
            |s, limit| s.playback.download_limit = limit,
        ),
        Setting::new(
            texts!("New downloads"),
            t!("What the dialog suggests. You can choose another quality for every title."),
            qualities,
            settings.playback.download_quality,
            |s, quality| s.playback.download_quality = quality,
        ),
    ]);
    if cfg!(mobile) && !is_tv() {
        list.push(Setting::switch(
            texts!("Only over Wi-Fi"),
            t!("Downloads wait while there is no Wi-Fi."),
            settings.playback.download_on_wifi_only,
            |s, on| s.playback.download_on_wifi_only = on,
        ));
    }
    list
}

fn details(settings: &Settings) -> Vec<Setting> {
    let ui = &settings.ui;
    let (formats, format) = date_formats(&ui.date_format);
    let mut list = vec![
        Setting::switch(
            texts!("Backdrops"),
            if is_tv() {
                t!("A large picture behind the title that is open or selected.")
            } else {
                t!("A large picture behind the title that is open.")
            },
            ui.backdrops,
            |s, on| s.ui.backdrops = on,
        ),
        Setting::switch(
            texts!("Theme songs"),
            t!("Plays the music of a film or show while its page is open."),
            ui.theme_songs,
            |s, on| s.ui.theme_songs = on,
        ),
        Setting::switch(
            texts!("Theme videos"),
            t!("Shows a video behind the page of a film or show, if the server has one."),
            ui.theme_videos,
            |s, on| s.ui.theme_videos = on,
        ),
    ];
    if ui.theme_songs || ui.theme_videos {
        list.push(Setting::new(
            texts!("Theme volume"),
            t!("How loud theme songs and theme videos are."),
            (1..=10).map(|n| (f64::from(n * 10), percent(n * 10))),
            ui.theme_song_volume,
            |s, volume| s.ui.theme_song_volume = volume,
        ));
    }
    list.extend([
        Setting::new(
            texts!("Movie and show layout"),
            t!("Classic poster makes the poster larger and the picture behind it smaller."),
            [(false, t!("Theme default")), (true, t!("Classic poster"))],
            ui.classic_details,
            |s, classic| s.ui.classic_details = classic,
        ),
        Setting::new(
            texts!("Actions"),
            if is_tv() {
                t!("The buttons on the page of an album, an artist, a book or a photo.")
            } else {
                t!("The buttons on the page of a title.")
            },
            [(true, t!("Icons")), (false, t!("Text"))],
            ui.action_icons,
            |s, icons| s.ui.action_icons = icons,
        ),
        Setting::new(
            texts!("Original title"),
            t!("The line below the name of a title that has another name in its own country."),
            [
                (OriginalTitle::Original, t!("Original")),
                (OriginalTitle::Romaji, t!("Romaji")),
                (OriginalTitle::Both, t!("Original and romaji")),
                (OriginalTitle::Hidden, t!("Hidden")),
            ],
            ui.original_title,
            |s, mode| s.ui.original_title = mode,
        ),
        Setting::new(
            texts!("Date format"),
            t!("How the day of a release is written."),
            formats,
            format,
            |s, format| s.ui.date_format = format,
        ),
    ]);
    list
}

fn media(settings: &Settings) -> Vec<Setting> {
    let ui = &settings.ui;
    let columns = [(None, t!("Auto").to_owned()), (Some(0), t!("Fit row").to_owned())].into_iter();
    vec![
        Setting::new(
            texts!("Cards per row"),
            t!("How many libraries are next to each other in My Media. Fit row shows all of them."),
            columns.chain((2..=16).map(|n| (Some(n), n.to_string()))),
            ui.media_columns,
            |s, columns| s.ui.media_columns = columns,
        ),
        Setting::new(
            texts!("Latest shows"),
            t!("What stands below a show in the rows with new titles."),
            [(false, t!("New and next episodes")), (true, t!("Years only"))],
            ui.hide_updated,
            |s, hide| s.ui.hide_updated = hide,
        ),
        Setting::new(
            texts!("Year alignment"),
            if is_tv() {
                t!("The place of the year below the cards of albums and artists.")
            } else {
                t!("The place of the year below a card.")
            },
            texts!(["Left", "Center", "Right"]).map(|side| (side.to_owned(), t(side))),
            ui.year_alignment.clone(),
            |s, side| s.ui.year_alignment = side,
        ),
        Setting::new(
            texts!("Episode layout"),
            t!("How the page of a season shows its episodes."),
            [(false, t!("Grid")), (true, t!("List"))],
            ui.episode_list,
            |s, list| s.ui.episode_list = list,
        ),
        Setting::new(
            texts!("Episode artwork"),
            t!("The picture on the card of an episode."),
            [
                (EpisodeArtwork::Still, t!("Episode still")),
                (EpisodeArtwork::Backdrop, t!("Series backdrop")),
                (EpisodeArtwork::Thumb, t!("Series thumb")),
            ],
            ui.episode_artwork,
            |s, artwork| s.ui.episode_artwork = artwork,
        ),
        Setting::new(
            texts!("Quick play"),
            if phone::is_phone() {
                t!("What the play sign on a picture does with a title that you have started.")
            } else {
                t!("What the button on a card does with a title that you have started.")
            },
            [(true, t!("Resume")), (false, t!("Start from beginning"))],
            ui.resume_quick_play,
            |s, resume| s.ui.resume_quick_play = resume,
        ),
    ]
}

fn display(known: &Known) -> Vec<Group> {
    let ui = &known.settings.ui;
    let mut screensaver = vec![Setting::new(
        texts!("Screensaver"),
        t!("Backdrops shows pictures from your library, Logo the moving logo on black."),
        [
            (Screensaver::None, t!("None")),
            (Screensaver::Backdrops, t!("Backdrops")),
            (Screensaver::Logo, t!("Logo")),
        ],
        ui.screensaver,
        |s, screensaver| s.ui.screensaver = screensaver,
    )];
    let is_on = ui.screensaver != Screensaver::None;
    if is_tv() && is_on {
        screensaver.push(Setting::new(
            texts!("When the remote is not used"),
            t!("A TV can go to sleep before the screensaver starts. This keeps it on."),
            [
                (true, t!("Stay on and show the screensaver")),
                (false, t!("Sleep as set on the TV")),
            ],
            ui.keep_tv_on,
            |s, on| s.ui.keep_tv_on = on,
        ));
    }
    if is_on {
        screensaver.push(Setting::new(
            texts!("Start screensaver after"),
            t!("Music and audiobooks go on while it is on the screen. A video that plays holds it off."),
            [1, 3, 5, 10, 15, 30]
                .into_iter()
                .map(|n| (n * 60, plural!("%{count} minute", "%{count} minutes", count = n))),
            ui.screensaver_time,
            |s, time| s.ui.screensaver_time = time,
        ));
    }
    if ui.screensaver == Screensaver::Backdrops {
        screensaver.push(Setting::new(
            texts!("Change picture every"),
            t!("How long one picture stays."),
            [5, 10, 15, 30, 60].into_iter().map(|n| (n, whole_seconds(n))),
            ui.backdrop_screensaver_interval,
            |s, interval| s.ui.backdrop_screensaver_interval = interval,
        ));
        let sources = [
            (String::new(), t!("Same library").to_owned()),
            ("all".into(), t!("All libraries").into()),
        ];
        let libraries = known.libraries.iter();
        let libraries = libraries.filter(|library| screensaver::has_artwork(&library.kind));
        let libraries = libraries.map(|library| (library.id.clone(), library.name.clone()));
        let sources: Vec<_> = sources.into_iter().chain(libraries).collect();
        let source = sources.iter().find(|(id, _)| *id == ui.screensaver_library);
        let source = source.map(|(id, _)| id.clone());
        // The server may not have the library any more that is set.
        let source = source.unwrap_or_else(|| ui.screensaver_library.clone());
        screensaver.extend([
            Setting::new(
                texts!("Artwork from"),
                t!("Same library follows the page that was open before."),
                sources,
                source,
                |s, library| s.ui.screensaver_library = library,
            ),
            Setting::new(
                texts!("Highest age rating"),
                t!("Titles above it, and titles without a rating, do not appear."),
                [
                    (0, t!("All ages (G, TV-G)")),
                    (7, "7 (TV-Y7)"),
                    (10, "10 (PG, TV-PG)"),
                    (13, "13 (PG-13)"),
                    (14, "14 (TV-14)"),
                    (17, "17 (R, TV-MA)"),
                    (18, t!("18 (NC-17, unrated)")),
                    (-1, t!("No limit")),
                ],
                ui.screensaver_agerating_max,
                |s, age| s.ui.screensaver_agerating_max = age,
            ),
        ]);
    }
    let channels = vec![
        Setting::switch(
            texts!("Favorite channels first"),
            if is_tv() || phone::is_phone() {
                t!("Puts the channels with a heart at the start of the list.")
            } else {
                t!("Puts the channels with a star at the start of the list.")
            },
            ui.favorite_channels_first,
            |s, on| s.ui.favorite_channels_first = on,
        ),
        Setting::new(
            texts!("Order of channels"),
            t!("Sorts the channels by number, or puts the one that you watched last first."),
            [
                (ChannelOrder::Number, t!("Number")),
                (ChannelOrder::DatePlayed, t!("Last watched first")),
            ],
            ui.channel_order,
            |s, order| s.ui.channel_order = order,
        ),
    ];
    vec![
        group(None, vec![app_language(known.settings)]),
        group(None, screensaver),
        group(Some(texts!("Live TV")), channels),
    ]
}

fn seconds(count: u32) -> String {
    match count {
        0 => t!("Off").into(),
        60.. => plural!("%{count} minute", "%{count} minutes", count = count / 60),
        _ => whole_seconds(count),
    }
}

fn whole_seconds(count: impl ToString) -> String {
    plural!("%{count} second", "%{count} seconds", count = count)
}

fn seek(name: &'static str, about: &'static str, current: f64, select: fn(&mut Settings, f64)) -> Setting {
    let mut choices = vec![5., 10., 15., 20., 30., 45., 60., 90., 120.];
    if !choices.contains(&current) {
        choices.push(current);
    }
    let choices = choices.into_iter().map(|n| (n, whole_seconds(n)));
    Setting::new(name, about, choices, current, select)
}

fn language(name: &'static str, about: &'static str, current: &str, select: fn(&mut Settings, String)) -> Setting {
    let languages = jfc_core::session::LANGUAGES;
    let known = languages.iter().find(|(_, codes)| codes.contains(&current));
    let is_known = current.is_empty() || known.is_some();
    let current = known.map_or_else(|| current.to_owned().into(), |(_, codes)| Cow::from(codes[0]));
    let own = (!is_known).then(|| (current.clone(), current.clone()));
    let mut names: Vec<_> = languages
        .iter()
        .map(|(name, codes)| (codes[0].into(), t(name).into()))
        .collect();
    names.sort_by_key(|(_, name): &(_, Cow<str>)| jfc_text::sort_key(name));
    let choices = std::iter::once((Cow::from(""), Cow::from(t!("Any language"))))
        .chain(names)
        .chain(own);
    Setting::new(name, about, choices, current, move |s, code| {
        select(s, code.into_owned())
    })
}

fn color(
    name: &'static str,
    about: &'static str,
    known: &'static [(&str, &'static str)],
    current: &str,
    select: fn(&mut Settings, String),
) -> Setting {
    let own = (!known.iter().any(|(color, _)| *color == current)).then(|| {
        let own = Cow::from(current.to_owned());
        (own.clone(), own)
    });
    let choices = known
        .iter()
        .map(|(color, name)| ((*color).into(), t(name).into()))
        .chain(own);
    let current = Cow::from(current.to_owned());
    Setting::new(name, about, choices, current, move |s, color| {
        select(s, color.into_owned())
    })
}

fn playback(known: &Known) -> Vec<Group> {
    let playback = &known.settings.playback;
    let mut first = vec![
        seek(
            texts!("Seek backward"),
            if phone::is_phone() {
                t!("How far the round arrow at the left goes back.")
            } else {
                t!("How far Left and the rewind button go back.")
            },
            playback.seek_back,
            |s, seconds| s.playback.seek_back = seconds,
        ),
        seek(
            texts!("Seek forward"),
            if phone::is_phone() {
                t!("How far the round arrow at the right goes ahead.")
            } else {
                t!("How far Right and the fast forward button go ahead.")
            },
            playback.seek_forward,
            |s, seconds| s.playback.seek_forward = seconds,
        ),
        Setting::new(
            texts!("Resume earlier"),
            t!("Repeats the last seconds when you go on with a title."),
            [0, 3, 5, 7, 10, 20, 30, 60, 120, 300]
                .into_iter()
                .map(|count| (count, seconds(count))),
            playback.resume_preroll,
            |s, seconds| s.playback.resume_preroll = seconds,
        ),
        language(
            texts!("Audio language"),
            t!("The app picks this language if a title has it."),
            &playback.audio_language,
            |s, language| s.playback.audio_language = language,
        ),
        language(
            texts!("Subtitle language"),
            t!("The app picks this language if a title has it."),
            &playback.subtitle_language,
            |s, language| s.playback.subtitle_language = language,
        ),
        Setting::switch(
            texts!("Play default audio track regardless of language"),
            t!("Uses the track that the file marks as its default, before the language above."),
            playback.play_default_audio,
            |s, on| s.playback.play_default_audio = on,
        ),
    ];
    if cfg!(target_os = "android") {
        first.push(Setting::new(
            texts!("Video output"),
            t!("Automatic is right for most devices. Straight to the screen keeps HDR and is the fastest."),
            [
                ("", t!("Automatic")),
                ("direct", t!("Straight to the screen")),
                ("gpu", t!("Graphics chip (no HDR)")),
                ("copy", t!("Processor (slow)")),
            ]
            .map(|(output, name)| (output.to_owned(), name)),
            playback.video_output.clone(),
            |s, output| s.playback.video_output = output,
        ));
    }
    #[cfg(target_os = "linux")]
    if super::hdr::is_offered() {
        first.push(Setting::new(
            texts!("Video output"),
            t!("Automatic shows HDR videos in HDR while the screen is in HDR mode."),
            [("", t!("Automatic")), ("gpu", t!("Graphics chip (no HDR)"))]
                .map(|(output, name)| (output.to_owned(), name)),
            playback.video_output.clone(),
            |s, output| s.playback.video_output = output,
        ));
    }
    let rates = [1, 2, 4, 8, 10, 15, 20, 40, 60, 80, 120];
    let rates = rates
        .into_iter()
        .map(|rate| (Some(rate * 1_000_000), t!("%{rate} Mbps", rate = rate)));
    first.extend([
        Setting::switch(
            texts!("Remember audio track"),
            t!("The next episode starts with the track that you have chosen."),
            playback.remember_audio,
            |s, on| s.playback.remember_audio = on,
        ),
        Setting::switch(
            texts!("Remember subtitle track"),
            t!("The next episode starts with the subtitles that you have chosen."),
            playback.remember_subtitles,
            |s, on| s.playback.remember_subtitles = on,
        ),
        Setting::new(
            texts!("Video quality"),
            t!("The server makes a video smaller if it needs more than this."),
            std::iter::once((None, t!("Automatic").to_owned())).chain(rates),
            playback.max_bitrate,
            |s, rate| s.playback.max_bitrate = rate,
        ),
        Setting::new(
            texts!("Video decoding"),
            t!("CPU helps when the picture has errors. It needs a fast processor."),
            [(false, t!("GPU (automatic)")), (true, "CPU")],
            playback.hwdec == "no",
            |s, cpu| s.playback.hwdec = if cpu { "no" } else { "auto-safe" }.into(),
        ),
    ]);
    if known.monitors.len() > 2 {
        first.push(Setting::new(
            texts!("Monitor for fullscreen"),
            t!("Where the window goes when it fills the screen."),
            known.monitors.clone(),
            playback.fullscreen_monitor.clone(),
            |s, name| s.playback.fullscreen_monitor = name,
        ));
    }
    first.extend([
        Setting::switch(
            texts!("Cinema mode"),
            t!("Plays the trailers and intros of the server before a film."),
            playback.cinema_mode,
            |s, on| s.playback.cinema_mode = on,
        ),
        Setting::switch(
            texts!("Allow remote playback control"),
            t!("Other devices that are signed in can start and stop videos here."),
            playback.remote_control,
            |s, on| s.playback.remote_control = on,
        ),
        Setting::switch(
            texts!("Autoplay next episode"),
            t!("Goes on with the next episode at the end of the one that plays."),
            playback.auto_play_next,
            |s, on| s.playback.auto_play_next = on,
        ),
        Setting::switch(
            texts!("Next episode popup"),
            t!("Offers the next episode shortly before the end."),
            playback.next_episode_popup,
            |s, on| s.playback.next_episode_popup = on,
        ),
        Setting::new(
            texts!("Ask if still watching"),
            if phone::is_phone() {
                t!("Stops when nobody has touched the screen for this many episodes.")
            } else {
                t!("Stops when nobody has pressed a button for this many episodes.")
            },
            [
                (0, t!("Never")),
                (2, t!("After 2 episodes")),
                (3, t!("After 3 episodes")),
                (5, t!("After 5 episodes")),
            ],
            playback.ask_after_episodes,
            |s, count| s.playback.ask_after_episodes = count,
        ),
        Setting::new(
            texts!("Subtitles"),
            t!("Smart shows them when the audio is not in your language."),
            [
                (SubtitleMode::Default, t!("Default")),
                (SubtitleMode::Always, t!("Always")),
                (SubtitleMode::OnlyForced, t!("Forced only")),
                (SubtitleMode::Smart, t!("Smart")),
                (SubtitleMode::None, t!("Off")),
            ],
            playback.subtitle_mode,
            |s, mode| s.playback.subtitle_mode = mode,
        ),
    ]);
    let skip = texts!(["Intro", "Recap", "Outro"]).map(|kind| {
        let about = match kind {
            "Intro" => t!("What happens when the server knows where the intro is."),
            "Recap" => t!("What happens when the server knows where the recap is."),
            _ => t!("What happens when the server knows where the credits are."),
        };
        Setting::new(
            kind,
            about,
            [
                (SkipMode::Ask, t!("Show button")),
                (SkipMode::Auto, t!("Skip")),
                (SkipMode::Off, t!("Off")),
            ],
            playback.skip.get(kind).copied().unwrap_or_default(),
            move |s, mode| {
                s.playback.skip.insert(kind.into(), mode);
            },
        )
    });
    let transcode = [
        ("hevc", "HEVC"),
        ("av1", "AV1"),
        ("h264-10bit", texts!("10-bit H.264")),
        ("hdr", "HDR"),
        ("dolby-vision", texts!("Dolby Vision")),
        ("1080p", texts!("Above 1080p")),
    ];
    let transcode = transcode.map(|(rule, name)| {
        let is_on = playback.transcode.contains(rule);
        let about = t!("The server converts these videos. Turn it on if they do not play well here.");
        Setting::switch(name, about, is_on, move |s, on| {
            if on {
                s.playback.transcode.insert(rule.into());
            } else {
                s.playback.transcode.remove(rule);
            }
        })
    });
    vec![
        group(None, first),
        group(
            Some(texts!("Player controls")),
            vec![
                Setting::new(
                    texts!("Playback time"),
                    t!("The seek bar shows elapsed and remaining time. The controls show elapsed and total time."),
                    [(true, t!("Beside the seek bar")), (false, t!("Beside Play"))],
                    playback.times_on_seek_bar,
                    |s, on| s.playback.times_on_seek_bar = on,
                ),
                Setting::new(
                    texts!("End time position"),
                    t!("Where to show when the video ends."),
                    [(true, t!("At the top")), (false, t!("Beside the buttons"))],
                    playback.end_time_on_top,
                    |s, on| s.playback.end_time_on_top = on,
                ),
            ],
        ),
        group(Some(texts!("Subtitle style")), subtitle_style(&playback.subtitle_style)),
        group(Some(texts!("Skip segments")), skip.into()),
        group(Some(texts!("Audio")), audio(playback, known.audio_devices)),
        group(Some(texts!("Always transcode")), transcode.into()),
        group(Some(texts!("Advanced")), advanced(playback)),
    ]
}

fn subtitle_style(style: &jfc_core::store::SubtitleStyle) -> Vec<Setting> {
    const COLORS: [(&str, &str); 9] = [
        ("#FFFFFFFF", texts!("White")),
        ("#FFC0C0C0", texts!("Gray")),
        ("#FF000000", texts!("Black")),
        ("#FFFFFF00", texts!("Yellow")),
        ("#FF00FF00", texts!("Green")),
        ("#FF00FFFF", texts!("Cyan")),
        ("#FF0000FF", texts!("Blue")),
        ("#FFFF00FF", texts!("Magenta")),
        ("#FFFF0000", texts!("Red")),
    ];
    const BACKGROUNDS: [(&str, &str); 4] = [
        ("#00000000", texts!("None")),
        ("#80000000", texts!("Translucent black")),
        ("#FF000000", texts!("Black")),
        ("#FFFFFFFF", texts!("White")),
    ];
    let fonts = ["sans-serif", "serif", "monospace", "cursive"].into_iter();
    let fonts = fonts.filter(|font| *font != style.font).chain([style.font.as_str()]);
    vec![
        Setting::new(
            texts!("Subtitle size"),
            t!("45 is the usual size."),
            player::SUBTITLE_SIZES
                .into_iter()
                .map(|(size, _)| (size, size.to_string())),
            style.size,
            |s, size| s.playback.subtitle_style.size = size,
        ),
        Setting::switch(
            texts!("Override styled subtitles"),
            t!("Uses the style from here also for subtitles that bring their own."),
            style.override_styled,
            |s, on| s.playback.subtitle_style.override_styled = on,
        ),
        Setting::new(
            texts!("Subtitle font"),
            t!("The shape of the letters."),
            fonts.map(|font| (font.to_owned(), font.to_owned())).collect::<Vec<_>>(),
            style.font.clone(),
            |s, font| s.playback.subtitle_style.font = font,
        ),
        color(
            texts!("Subtitle color"),
            t!("The color of the letters."),
            &COLORS,
            &style.color,
            |s, color| s.playback.subtitle_style.color = color,
        ),
        color(
            texts!("Outline color"),
            t!("The color of the line around the letters."),
            &COLORS,
            &style.outline_color,
            |s, color| s.playback.subtitle_style.outline_color = color,
        ),
        color(
            texts!("Background"),
            t!("The box behind the text."),
            &BACKGROUNDS,
            &style.background_color,
            |s, color| s.playback.subtitle_style.background_color = color,
        ),
        Setting::new(
            texts!("Outline size"),
            t!("How thick the line around the letters is."),
            [0., 1., 2., 3., 4., 5., 6.].into_iter().map(|size: f64| {
                (
                    size,
                    if size == 0. {
                        t!("None").into()
                    } else {
                        size.to_string()
                    },
                )
            }),
            style.outline_size,
            |s, size| s.playback.subtitle_style.outline_size = size,
        ),
        Setting::switch(
            texts!("Bold"),
            t!("Thicker letters are easier to read from far away."),
            style.bold,
            |s, bold| s.playback.subtitle_style.bold = bold,
        ),
        Setting::new(
            texts!("Vertical position"),
            t!("How far down the text is."),
            [
                (100, t!("Bottom").to_owned()),
                (95, percent(95)),
                (90, percent(90)),
                (80, percent(80)),
                (50, t!("Middle").to_owned()),
                (10, t!("Top").to_owned()),
            ],
            style.position,
            |s, position| s.playback.subtitle_style.position = position,
        ),
    ]
}

fn audio(playback: &jfc_core::store::Playback, connected: &[AudioDevice]) -> Vec<Setting> {
    let connected = connected.iter().filter(|device| device.name != "auto");
    let connected = connected.map(|device| (device.name.clone(), device.description.clone()));
    let mut devices: Vec<_> = [("auto".to_owned(), t!("Auto").to_owned())]
        .into_iter()
        .chain(connected)
        .collect();
    if !devices.iter().any(|(name, _)| *name == playback.audio_device) {
        devices.push((playback.audio_device.clone(), t!("Not connected").into()));
    }
    let mut list = vec![
        Setting::new(
            texts!("Output device"),
            t!("Where the sound comes out."),
            devices,
            playback.audio_device.clone(),
            |s, device| s.playback.audio_device = device,
        ),
        Setting::new(
            texts!("Speakers"),
            t!("Auto asks the device how many there are."),
            [
                ("auto-safe", t!("Auto")),
                ("stereo", t!("Stereo")),
                ("5.1", "5.1"),
                ("7.1", "7.1"),
            ]
            .map(|(layout, name)| (layout.to_owned(), name)),
            playback.audio_channels.clone(),
            |s, layout| s.playback.audio_channels = layout,
        ),
    ];
    // The mpv for Android can do neither.
    if !cfg!(target_os = "android") {
        list.push(Setting::switch(
            texts!("Exclusive mode"),
            t!("No other app can play sound at the same time. Not every device can do it."),
            playback.audio_exclusive,
            |s, on| s.playback.audio_exclusive = on,
        ));
        list.push(Setting::new(
            texts!("Passthrough"),
            t!("Sends the sound as it is to a receiver or soundbar, which has to know the format."),
            [
                ("", t!("Off")),
                ("ac3,dts", t!("Dolby Digital, DTS")),
                ("ac3,eac3,dts-hd,truehd", t!("All formats")),
            ]
            .map(|(formats, name)| (formats.to_owned(), name)),
            playback.audio_passthrough.clone(),
            |s, formats| s.playback.audio_passthrough = formats,
        ));
    }
    list.extend([
        Setting::new(
            texts!("Volume normalization"),
            t!("Plays songs equally loud, one by one or by album."),
            [
                (Normalization::Off, t!("Off")),
                (Normalization::Track, t!("Track")),
                (Normalization::Album, t!("Album")),
            ],
            playback.normalization,
            |s, mode| s.playback.normalization = mode,
        ),
        Setting::switch(
            texts!("Night mode, quieter effects and louder speech"),
            t!("Makes loud parts quieter, so that speech is easy to hear at a low volume."),
            playback.audio_night_mode,
            |s, on| s.playback.audio_night_mode = on,
        ),
    ]);
    list
}

fn advanced(playback: &jfc_core::store::Playback) -> Vec<Setting> {
    let mut list = vec![Setting::new(
        texts!("Deinterlacing"),
        t!("Removes the lines in the picture of old recordings and TV channels."),
        [("no", t!("Off")), ("auto", t!("Auto")), ("yes", t!("On"))].map(|(mode, name)| (mode.to_owned(), name)),
        playback.deinterlace.clone(),
        |s, mode| s.playback.deinterlace = mode,
    )];
    if cfg!(windows) {
        list.push(Setting::switch(
            texts!("Match refresh rate in fullscreen"),
            t!("Changes the rate of the monitor to the one of the video, so that it moves smoothly."),
            playback.match_refresh_rate,
            |s, on| s.playback.match_refresh_rate = on,
        ));
    }
    list.push(Setting::new(
        texts!("Cache size"),
        t!("How much of a video is loaded ahead. More helps on a slow connection and takes memory."),
        [50, 150, 500, 1000, 2000]
            .into_iter()
            .map(|size| (size, t!("%{size} MB", size = size))),
        playback.cache_mib,
        |s, size| s.playback.cache_mib = size,
    ));
    // Nobody can put this file on a phone or a TV, but it may have been turned on before.
    if !cfg!(mobile) || playback.use_mpv_config {
        list.push(Setting::switch(
            texts!("Use mpv.conf"),
            t!("Reads the settings of mpv from a file in the folder of the app."),
            playback.use_mpv_config,
            |s, on| s.playback.use_mpv_config = on,
        ));
    }
    list
}

impl Desktop {
    pub(super) fn settings_of(&self, section: SettingsSection, monitors: Vec<(String, String)>) -> Vec<Group> {
        let places = download_places();
        let known = Known {
            settings: &self.store.get(),
            audio_devices: &self.audio_devices,
            monitors,
            libraries: &self.home.libraries,
            places: &places,
            is_moving: self.downloads.moving.is_some(),
        };
        let mut groups = of(section, &known);
        if phone::is_phone() {
            for group in &mut groups {
                group.settings.retain(|setting| !NOT_ON_PHONES.contains(&setting.name));
            }
        }
        groups
    }

    pub(super) fn change_setting(&mut self, change: &Change) {
        self.store.update(change);
    }
}

#[cfg(test)]
mod tests {
    use super::{Known, NOT_ON_PHONES, Settings, SettingsSection, browse, of};

    #[test]
    fn what_a_phone_leaves_out_is_a_setting() {
        let settings = Settings::default();
        let known = Known {
            settings: &settings,
            audio_devices: &[],
            monitors: Vec::new(),
            libraries: &[],
            places: &[],
            is_moving: false,
        };
        let sections = [
            SettingsSection::Details,
            SettingsSection::Media,
            SettingsSection::Playback,
        ];
        let groups = sections.into_iter().flat_map(|section| of(section, &known));
        let names: Vec<_> = groups
            .flat_map(|group| group.settings)
            .map(|setting| setting.name)
            .collect();
        for name in NOT_ON_PHONES {
            assert!(names.contains(&name), "{name}");
        }
        assert!(names.len() > NOT_ON_PHONES.len());
    }

    #[test]
    fn languages_have_the_order_of_their_names() {
        let names = jfc_core::session::LANGUAGES
            .iter()
            .map(|(name, _)| jfc_text::sort_key(name));
        assert!(names.is_sorted());
    }

    #[test]
    fn the_downloads_move_to_one_place_at_a_time() {
        let mut settings = Settings::default();
        settings.playback.download_folder = "/card/downloads".into();
        let places = [("/card".to_owned(), "SD card".to_owned())];
        let place = |is_moving| {
            let known = Known {
                settings: &settings,
                audio_devices: &[],
                monitors: Vec::new(),
                libraries: &[],
                places: &places,
                is_moving,
            };
            super::place(&known)
        };
        let names = |is_moving| {
            let choices = (place(is_moving).choices)();
            choices.into_iter().map(|choice| choice.name).collect::<Vec<_>>()
        };
        assert_eq!((names(false).len(), names(true)), (2, vec!["SD card".to_owned()]));
        // The place before is not forgotten.
        let mut changed = settings.clone();
        (place(false).choices)()[0].change.as_ref()(&mut changed);
        assert_eq!(changed.playback.download_folder, "");
        assert_eq!(changed.playback.download_folders_before, ["/card/downloads"]);
    }

    #[test]
    fn a_library_that_is_gone_is_not_the_same_library() {
        let mut settings = Settings::default();
        let films = browse::Library {
            id: "films".into(),
            name: "Films".into(),
            kind: "movies".into(),
            my_media: true,
            latest: None,
        };
        let mut shown = |library: &str| {
            settings.ui.screensaver_library = library.into();
            let known = Known {
                settings: &settings,
                audio_devices: &[],
                monitors: Vec::new(),
                libraries: std::slice::from_ref(&films),
                places: &[],
                is_moving: false,
            };
            let groups = of(SettingsSection::Display, &known);
            let mut all = groups.into_iter().flat_map(|group| group.settings);
            all.find(|setting| setting.name == "Artwork from").unwrap().value
        };
        assert_eq!(shown("").as_deref(), Some("Same library"));
        assert_eq!(shown("films").as_deref(), Some("Films"));
        assert_eq!(shown("gone"), None);
    }
}
