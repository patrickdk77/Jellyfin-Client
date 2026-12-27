//! The settings that have a list of values. The desktop and a TV show the same ones, each in its own form.
use super::*;
use jfc_core::{
    skip::SkipMode,
    store::{ChannelOrder, EpisodeArtwork, Normalization, OriginalTitle, Screensaver, SubtitleMode},
};
use std::{borrow::Cow, rc::Rc};

type Change = dyn Fn(&mut Settings);

pub(super) struct Choice {
    pub(super) name: String,
    pub(super) is_on: bool,
    pub(super) change: Rc<Change>,
}

pub(super) struct Setting {
    pub(super) name: &'static str,
    /// What it does. Only a TV shows it.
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
        Self::new(name, about, [(true, "On"), (false, "Off")], is_on, select)
    }

    /// What the user gets by pressing the button of a switch.
    pub(super) fn other(&self) -> Option<Rc<Change>> {
        if !matches!(self.value.as_deref(), Some("On" | "Off")) {
            return None;
        }
        let choices = (self.choices)();
        let is_switch = choices.len() == 2
            && choices
                .iter()
                .all(|choice| matches!(choice.name.as_str(), "On" | "Off"));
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
        SettingsSection::Home => vec![group(Some("Next Up"), next_up(known.settings))],
        SettingsSection::Details => vec![group(None, details(known.settings))],
        SettingsSection::Media => vec![group(None, media(known.settings))],
        SettingsSection::Display => display(known),
        SettingsSection::Playback => playback(known),
        _ => Vec::new(),
    }
}

fn next_up(settings: &Settings) -> Vec<Setting> {
    vec![
        Setting::new(
            "Keep shows you stopped watching",
            "A show leaves Next Up when you have not watched it for this long.",
            [
                (0, "Always"),
                (30, "30 days"),
                (90, "90 days"),
                (180, "180 days"),
                (365, "1 year"),
                (730, "2 years"),
            ],
            settings.ui.max_days_for_next_up,
            |s, days| s.ui.max_days_for_next_up = days,
        ),
        Setting::switch(
            "Include shows you watch again",
            "Next Up also has the next episode of a show that you have finished before.",
            settings.ui.rewatching_in_next_up,
            |s, on| s.ui.rewatching_in_next_up = on,
        ),
    ]
}

fn details(settings: &Settings) -> Vec<Setting> {
    let ui = &settings.ui;
    let example = jiff::civil::date(2026, 4, 17);
    let mut list = vec![
        Setting::switch(
            "Backdrops",
            "A large picture behind the title that is open or selected.",
            ui.backdrops,
            |s, on| s.ui.backdrops = on,
        ),
        Setting::switch(
            "Theme songs",
            "Plays the music of a film or show while its page is open.",
            ui.theme_songs,
            |s, on| s.ui.theme_songs = on,
        ),
        Setting::switch(
            "Theme videos",
            "Shows a video behind the page of a film or show, if the server has one.",
            ui.theme_videos,
            |s, on| s.ui.theme_videos = on,
        ),
    ];
    if ui.theme_songs || ui.theme_videos {
        list.push(Setting::new(
            "Theme volume",
            "How loud theme songs and theme videos are.",
            (1..=10).map(|n| (f64::from(n * 10), format!("{}%", n * 10))),
            ui.theme_song_volume,
            |s, volume| s.ui.theme_song_volume = volume,
        ));
    }
    list.extend([
        Setting::new(
            "Movie and show layout",
            "",
            [(false, "Theme default"), (true, "Classic poster")],
            ui.classic_details,
            |s, classic| s.ui.classic_details = classic,
        ),
        Setting::new(
            "Actions",
            "The buttons on the page of an album, an artist, a book or a photo.",
            [(true, "Icons"), (false, "Text")],
            ui.action_icons,
            |s, icons| s.ui.action_icons = icons,
        ),
        Setting::new(
            "Original title",
            "The line below the name of a title that has another name in its own country.",
            [
                (OriginalTitle::Original, "Original"),
                (OriginalTitle::Romaji, "Romaji"),
                (OriginalTitle::Both, "Original and romaji"),
                (OriginalTitle::Hidden, "Hidden"),
            ],
            ui.original_title,
            |s, mode| s.ui.original_title = mode,
        ),
        Setting::new(
            "Date format",
            "How the day of a release is written.",
            browse::DATE_FORMATS
                .iter()
                .map(move |&format| (format.to_owned(), example.strftime(format).to_string())),
            ui.date_format.clone(),
            |s, format| s.ui.date_format = format,
        ),
    ]);
    list
}

fn media(settings: &Settings) -> Vec<Setting> {
    let ui = &settings.ui;
    let columns = [(None, "Auto".to_owned()), (Some(0), "Fit row".to_owned())].into_iter();
    vec![
        Setting::new(
            "Cards per row",
            "",
            columns.chain((2..=16).map(|n| (Some(n), n.to_string()))),
            ui.media_columns,
            |s, columns| s.ui.media_columns = columns,
        ),
        Setting::new(
            "Latest shows",
            "",
            [(false, "Updated \u{b7} Years"), (true, "Years only")],
            ui.hide_updated,
            |s, hide| s.ui.hide_updated = hide,
        ),
        Setting::new(
            "Year alignment",
            "The place of the year below the cards of albums and artists.",
            ["Left", "Center", "Right"].map(|side| (side.to_owned(), side)),
            ui.year_alignment.clone(),
            |s, side| s.ui.year_alignment = side,
        ),
        Setting::new(
            "Episode layout",
            "",
            [(false, "Grid"), (true, "List")],
            ui.episode_list,
            |s, list| s.ui.episode_list = list,
        ),
        Setting::new(
            "Episode artwork",
            "The picture on the card of an episode.",
            [
                (EpisodeArtwork::Still, "Episode still"),
                (EpisodeArtwork::Backdrop, "Series backdrop"),
                (EpisodeArtwork::Thumb, "Series thumb"),
            ],
            ui.episode_artwork,
            |s, artwork| s.ui.episode_artwork = artwork,
        ),
        Setting::new(
            "Quick play",
            "",
            [(true, "Resume"), (false, "Start from beginning")],
            ui.resume_quick_play,
            |s, resume| s.ui.resume_quick_play = resume,
        ),
    ]
}

fn display(known: &Known) -> Vec<Group> {
    let ui = &known.settings.ui;
    let mut screensaver = vec![Setting::new(
        "Screensaver",
        "Backdrops shows pictures from your library, Logo the moving logo on black.",
        [
            (Screensaver::None, "None"),
            (Screensaver::Backdrops, "Backdrops"),
            (Screensaver::Logo, "Logo"),
        ],
        ui.screensaver,
        |s, screensaver| s.ui.screensaver = screensaver,
    )];
    let is_on = ui.screensaver != Screensaver::None;
    if is_tv() && is_on {
        screensaver.push(Setting::new(
            "When the remote is not used",
            "A TV can go to sleep before the screensaver starts. This keeps it on.",
            [
                (true, "Stay on and show the screensaver"),
                (false, "Sleep as set on the TV"),
            ],
            ui.keep_tv_on,
            |s, on| s.ui.keep_tv_on = on,
        ));
    }
    if is_on {
        screensaver.push(Setting::new(
            "Start screensaver after",
            "Music and audiobooks go on while it is on the screen. A video that plays holds it off.",
            [1, 3, 5, 10, 15, 30]
                .into_iter()
                .map(|n| (n * 60, format!("{n} minute{}", if n == 1 { "" } else { "s" }))),
            ui.screensaver_time,
            |s, time| s.ui.screensaver_time = time,
        ));
    }
    if ui.screensaver == Screensaver::Backdrops {
        screensaver.push(Setting::new(
            "Change picture every",
            "How long one picture stays.",
            [5, 10, 15, 30, 60].into_iter().map(|n| (n, format!("{n} seconds"))),
            ui.backdrop_screensaver_interval,
            |s, interval| s.ui.backdrop_screensaver_interval = interval,
        ));
        let sources = [
            (String::new(), "Same library".to_owned()),
            ("all".into(), "All libraries".into()),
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
                "Artwork from",
                "Same library follows the page that was open before.",
                sources,
                source,
                |s, library| s.ui.screensaver_library = library,
            ),
            Setting::new(
                "Highest age rating",
                "Titles above it, and titles without a rating, do not appear.",
                [
                    (0, "All ages (G, TV-G)"),
                    (7, "7 (TV-Y7)"),
                    (10, "10 (PG, TV-PG)"),
                    (13, "13 (PG-13)"),
                    (14, "14 (TV-14)"),
                    (17, "17 (R, TV-MA)"),
                    (18, "18 (NC-17, unrated)"),
                    (-1, "No limit"),
                ],
                ui.screensaver_agerating_max,
                |s, age| s.ui.screensaver_agerating_max = age,
            ),
        ]);
    }
    let channels = vec![
        Setting::switch(
            "Favorite channels first",
            "Puts the channels with a heart at the start of the list.",
            ui.favorite_channels_first,
            |s, on| s.ui.favorite_channels_first = on,
        ),
        Setting::new(
            "Order of channels",
            "Sorts the channels by number, or puts the one that you watched last first.",
            [
                (ChannelOrder::Number, "Number"),
                (ChannelOrder::DatePlayed, "Last watched first"),
            ],
            ui.channel_order,
            |s, order| s.ui.channel_order = order,
        ),
    ];
    vec![group(None, screensaver), group(Some("Live TV"), channels)]
}

fn seconds(count: u32) -> String {
    match count {
        0 => "Off".into(),
        60 => "1 minute".into(),
        61.. => format!("{} minutes", count / 60),
        _ => format!("{count} seconds"),
    }
}

fn seek(name: &'static str, about: &'static str, current: f64, select: fn(&mut Settings, f64)) -> Setting {
    let mut choices = vec![5., 10., 15., 20., 30., 45., 60., 90., 120.];
    if !choices.contains(&current) {
        choices.push(current);
    }
    let choices = choices.into_iter().map(|n| (n, format!("{n} seconds")));
    Setting::new(name, about, choices, current, select)
}

fn language(name: &'static str, about: &'static str, current: &str, select: fn(&mut Settings, String)) -> Setting {
    let languages = jfc_core::session::LANGUAGES;
    let known = languages.iter().find(|(_, codes)| codes.contains(&current));
    let is_known = current.is_empty() || known.is_some();
    let current = known.map_or_else(|| current.to_owned().into(), |(_, codes)| Cow::from(codes[0]));
    let own = (!is_known).then(|| (current.clone(), current.clone()));
    let choices = std::iter::once((Cow::from(""), Cow::from("Any language")))
        .chain(languages.iter().map(|(name, codes)| (codes[0].into(), (*name).into())))
        .chain(own);
    Setting::new(name, about, choices, current, move |s, code| {
        select(s, code.into_owned())
    })
}

fn color(
    name: &'static str,
    about: &'static str,
    known: &'static [(&str, &str)],
    current: &str,
    select: fn(&mut Settings, String),
) -> Setting {
    let own = (!known.iter().any(|(color, _)| *color == current)).then(|| {
        let own = Cow::from(current.to_owned());
        (own.clone(), own)
    });
    let choices = known
        .iter()
        .map(|(color, name)| ((*color).into(), (*name).into()))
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
            "Seek backward",
            "How far Left and the rewind button go back.",
            playback.seek_back,
            |s, seconds| s.playback.seek_back = seconds,
        ),
        seek(
            "Seek forward",
            "How far Right and the fast forward button go ahead.",
            playback.seek_forward,
            |s, seconds| s.playback.seek_forward = seconds,
        ),
        Setting::new(
            "Resume earlier",
            "Repeats the last seconds when you go on with a title.",
            [0, 3, 5, 7, 10, 20, 30, 60, 120, 300]
                .into_iter()
                .map(|count| (count, seconds(count))),
            playback.resume_preroll,
            |s, seconds| s.playback.resume_preroll = seconds,
        ),
        language(
            "Audio language",
            "The app picks this language if a title has it.",
            &playback.audio_language,
            |s, language| s.playback.audio_language = language,
        ),
        language(
            "Subtitle language",
            "The app picks this language if a title has it.",
            &playback.subtitle_language,
            |s, language| s.playback.subtitle_language = language,
        ),
        Setting::switch(
            "Play default audio track regardless of language",
            "Uses the track that the file marks as its default, before the language above.",
            playback.play_default_audio,
            |s, on| s.playback.play_default_audio = on,
        ),
    ];
    if cfg!(target_os = "android") {
        first.push(Setting::new(
            "Video output",
            "Automatic is right for most devices. Straight to the screen keeps HDR and is the fastest.",
            [
                ("", "Automatic"),
                ("direct", "Straight to the screen"),
                ("gpu", "Graphics chip (no HDR)"),
                ("copy", "Processor (slow)"),
            ]
            .map(|(output, name)| (output.to_owned(), name)),
            playback.video_output.clone(),
            |s, output| s.playback.video_output = output,
        ));
    }
    #[cfg(target_os = "linux")]
    if super::hdr::is_offered() {
        first.push(Setting::new(
            "Video output",
            "Automatic shows HDR videos in HDR while the screen is in HDR mode.",
            [("", "Automatic"), ("gpu", "Graphics chip (no HDR)")].map(|(output, name)| (output.to_owned(), name)),
            playback.video_output.clone(),
            |s, output| s.playback.video_output = output,
        ));
    }
    let rates = [1, 2, 4, 8, 10, 15, 20, 40, 60, 80, 120];
    let rates = rates
        .into_iter()
        .map(|rate| (Some(rate * 1_000_000), format!("{rate} Mbps")));
    first.extend([
        Setting::switch(
            "Remember audio track",
            "The next episode starts with the track that you have chosen.",
            playback.remember_audio,
            |s, on| s.playback.remember_audio = on,
        ),
        Setting::switch(
            "Remember subtitle track",
            "The next episode starts with the subtitles that you have chosen.",
            playback.remember_subtitles,
            |s, on| s.playback.remember_subtitles = on,
        ),
        Setting::new(
            "Video quality",
            "The server makes a video smaller if it needs more than this.",
            std::iter::once((None, "Automatic".to_owned())).chain(rates),
            playback.max_bitrate,
            |s, rate| s.playback.max_bitrate = rate,
        ),
        Setting::new(
            "Video decoding",
            "CPU helps when the picture has errors. It needs a fast processor.",
            [(false, "GPU (automatic)"), (true, "CPU")],
            playback.hwdec == "no",
            |s, cpu| s.playback.hwdec = if cpu { "no" } else { "auto-safe" }.into(),
        ),
    ]);
    if known.monitors.len() > 2 {
        first.push(Setting::new(
            "Monitor for fullscreen",
            "",
            known.monitors.clone(),
            playback.fullscreen_monitor.clone(),
            |s, name| s.playback.fullscreen_monitor = name,
        ));
    }
    first.extend([
        Setting::switch(
            "Cinema mode",
            "Plays the trailers and intros of the server before a film.",
            playback.cinema_mode,
            |s, on| s.playback.cinema_mode = on,
        ),
        Setting::switch(
            "Allow remote playback control",
            "Other devices that are signed in can start and stop videos here.",
            playback.remote_control,
            |s, on| s.playback.remote_control = on,
        ),
        Setting::switch(
            "Autoplay next episode",
            "Goes on with the next episode at the end of the one that plays.",
            playback.auto_play_next,
            |s, on| s.playback.auto_play_next = on,
        ),
        Setting::switch(
            "Next episode popup",
            "Offers the next episode shortly before the end.",
            playback.next_episode_popup,
            |s, on| s.playback.next_episode_popup = on,
        ),
        Setting::new(
            "Ask if still watching",
            "Stops when nobody has pressed a button for this many episodes.",
            [
                (0, "Never"),
                (2, "After 2 episodes"),
                (3, "After 3 episodes"),
                (5, "After 5 episodes"),
            ],
            playback.ask_after_episodes,
            |s, count| s.playback.ask_after_episodes = count,
        ),
        Setting::new(
            "Subtitles",
            "Smart shows them when the audio is not in your language.",
            [
                (SubtitleMode::Default, "Default"),
                (SubtitleMode::Always, "Always"),
                (SubtitleMode::OnlyForced, "Forced only"),
                (SubtitleMode::Smart, "Smart"),
                (SubtitleMode::None, "Off"),
            ],
            playback.subtitle_mode,
            |s, mode| s.playback.subtitle_mode = mode,
        ),
    ]);
    let skip = ["Intro", "Recap", "Outro"].map(|kind| {
        let about = match kind {
            "Intro" => "What happens when the server knows where the intro is.",
            "Recap" => "What happens when the server knows where the recap is.",
            _ => "What happens when the server knows where the credits are.",
        };
        Setting::new(
            kind,
            about,
            [
                (SkipMode::Ask, "Show button"),
                (SkipMode::Auto, "Skip"),
                (SkipMode::Off, "Off"),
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
        ("h264-10bit", "10-bit H.264"),
        ("hdr", "HDR"),
        ("dolby-vision", "Dolby Vision"),
        ("1080p", "Above 1080p"),
    ];
    let transcode = transcode.map(|(rule, name)| {
        let is_on = playback.transcode.contains(rule);
        let about = "The server converts these videos. Turn it on if they do not play well here.";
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
        group(Some("Subtitle style"), subtitle_style(&playback.subtitle_style)),
        group(Some("Skip segments"), skip.into()),
        group(Some("Audio"), audio(playback, known.audio_devices)),
        group(Some("Always transcode"), transcode.into()),
        group(Some("Advanced"), advanced(playback)),
    ]
}

fn subtitle_style(style: &jfc_core::store::SubtitleStyle) -> Vec<Setting> {
    const COLORS: [(&str, &str); 9] = [
        ("#FFFFFFFF", "White"),
        ("#FFC0C0C0", "Gray"),
        ("#FF000000", "Black"),
        ("#FFFFFF00", "Yellow"),
        ("#FF00FF00", "Green"),
        ("#FF00FFFF", "Cyan"),
        ("#FF0000FF", "Blue"),
        ("#FFFF00FF", "Magenta"),
        ("#FFFF0000", "Red"),
    ];
    const BACKGROUNDS: [(&str, &str); 4] = [
        ("#00000000", "None"),
        ("#80000000", "Translucent black"),
        ("#FF000000", "Black"),
        ("#FFFFFFFF", "White"),
    ];
    let fonts = ["sans-serif", "serif", "monospace", "cursive"].into_iter();
    let fonts = fonts.filter(|font| *font != style.font).chain([style.font.as_str()]);
    vec![
        Setting::new(
            "Subtitle size",
            "45 is the usual size.",
            player::SUBTITLE_SIZES
                .into_iter()
                .map(|(size, _)| (size, size.to_string())),
            style.size,
            |s, size| s.playback.subtitle_style.size = size,
        ),
        Setting::switch(
            "Override styled subtitles",
            "Uses the style from here also for subtitles that bring their own.",
            style.override_styled,
            |s, on| s.playback.subtitle_style.override_styled = on,
        ),
        Setting::new(
            "Subtitle font",
            "The shape of the letters.",
            fonts.map(|font| (font.to_owned(), font.to_owned())).collect::<Vec<_>>(),
            style.font.clone(),
            |s, font| s.playback.subtitle_style.font = font,
        ),
        color(
            "Subtitle color",
            "The color of the letters.",
            &COLORS,
            &style.color,
            |s, color| s.playback.subtitle_style.color = color,
        ),
        color(
            "Outline color",
            "The color of the line around the letters.",
            &COLORS,
            &style.outline_color,
            |s, color| s.playback.subtitle_style.outline_color = color,
        ),
        color(
            "Background",
            "The box behind the text.",
            &BACKGROUNDS,
            &style.background_color,
            |s, color| s.playback.subtitle_style.background_color = color,
        ),
        Setting::new(
            "Outline size",
            "How thick the line around the letters is.",
            [0., 1., 2., 3., 4., 5., 6.]
                .into_iter()
                .map(|size: f64| (size, if size == 0. { "None".into() } else { size.to_string() })),
            style.outline_size,
            |s, size| s.playback.subtitle_style.outline_size = size,
        ),
        Setting::switch(
            "Bold",
            "Thicker letters are easier to read from far away.",
            style.bold,
            |s, bold| s.playback.subtitle_style.bold = bold,
        ),
        Setting::new(
            "Vertical position",
            "How far down the text is.",
            [
                (100, "Bottom"),
                (95, "95%"),
                (90, "90%"),
                (80, "80%"),
                (50, "Middle"),
                (10, "Top"),
            ],
            style.position,
            |s, position| s.playback.subtitle_style.position = position,
        ),
    ]
}

fn audio(playback: &jfc_core::store::Playback, connected: &[AudioDevice]) -> Vec<Setting> {
    let connected = connected.iter().filter(|device| device.name != "auto");
    let connected = connected.map(|device| (device.name.clone(), device.description.clone()));
    let mut devices: Vec<_> = [("auto".to_owned(), "Auto".to_owned())]
        .into_iter()
        .chain(connected)
        .collect();
    if !devices.iter().any(|(name, _)| *name == playback.audio_device) {
        devices.push((playback.audio_device.clone(), "Not connected".into()));
    }
    let mut list = vec![
        Setting::new(
            "Output device",
            "Where the sound comes out.",
            devices,
            playback.audio_device.clone(),
            |s, device| s.playback.audio_device = device,
        ),
        Setting::new(
            "Speakers",
            "Auto asks the device how many there are.",
            [
                ("auto-safe", "Auto"),
                ("stereo", "Stereo"),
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
            "Exclusive mode",
            "No other app can play sound at the same time. Not every device can do it.",
            playback.audio_exclusive,
            |s, on| s.playback.audio_exclusive = on,
        ));
        list.push(Setting::new(
            "Passthrough",
            "Sends the sound as it is to a receiver or soundbar, which has to know the format.",
            [
                ("", "Off"),
                ("ac3,dts", "Dolby Digital, DTS"),
                ("ac3,eac3,dts-hd,truehd", "All formats"),
            ]
            .map(|(formats, name)| (formats.to_owned(), name)),
            playback.audio_passthrough.clone(),
            |s, formats| s.playback.audio_passthrough = formats,
        ));
    }
    list.extend([
        Setting::new(
            "Volume normalization",
            "Plays songs equally loud, one by one or by album.",
            [
                (Normalization::Off, "Off"),
                (Normalization::Track, "Track"),
                (Normalization::Album, "Album"),
            ],
            playback.normalization,
            |s, mode| s.playback.normalization = mode,
        ),
        Setting::switch(
            "Night mode, quieter effects and louder speech",
            "Makes loud parts quieter, so that speech is easy to hear at a low volume.",
            playback.audio_night_mode,
            |s, on| s.playback.audio_night_mode = on,
        ),
    ]);
    list
}

fn advanced(playback: &jfc_core::store::Playback) -> Vec<Setting> {
    let mut list = vec![Setting::new(
        "Deinterlacing",
        "Removes the lines in the picture of old recordings and TV channels.",
        [("no", "Off"), ("auto", "Auto"), ("yes", "On")].map(|(mode, name)| (mode.to_owned(), name)),
        playback.deinterlace.clone(),
        |s, mode| s.playback.deinterlace = mode,
    )];
    if cfg!(windows) {
        list.push(Setting::switch(
            "Match refresh rate in fullscreen",
            "",
            playback.match_refresh_rate,
            |s, on| s.playback.match_refresh_rate = on,
        ));
    }
    list.push(Setting::new(
        "Cache size",
        "How much of a video is loaded ahead. More helps on a slow connection and takes memory.",
        [50, 150, 500, 1000, 2000]
            .into_iter()
            .map(|size| (size, format!("{size} MB"))),
        playback.cache_mib,
        |s, size| s.playback.cache_mib = size,
    ));
    // Nobody can put this file on a phone or a TV, but it may have been turned on before.
    if !cfg!(mobile) || playback.use_mpv_config {
        list.push(Setting::switch(
            "Use mpv.conf",
            "Reads the settings of mpv from a file in the folder of the app.",
            playback.use_mpv_config,
            |s, on| s.playback.use_mpv_config = on,
        ));
    }
    list
}

impl Desktop {
    pub(super) fn settings_of(&self, section: SettingsSection, monitors: Vec<(String, String)>) -> Vec<Group> {
        let known = Known {
            settings: &self.store.get(),
            audio_devices: &self.audio_devices,
            monitors,
            libraries: &self.home.libraries,
        };
        of(section, &known)
    }

    pub(super) fn change_setting(&mut self, change: &Change) {
        self.store.update(change);
    }
}

#[cfg(test)]
mod tests {
    use super::{Known, Settings, SettingsSection, browse, of};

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
