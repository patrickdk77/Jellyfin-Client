//! What a phone calls the settings of the server, in groups. The server only has the names of the fields.

use jfc_text::texts;

/// A field of the server, its name, and a sentence about it.
pub(super) type Named = (&'static str, &'static str, &'static str);

/// Fields that belong together. The first group of a form has no heading.
pub(super) type Group = (&'static str, &'static [Named]);

/// The sentence below a field with one entry in each line.
pub(super) const EACH: &str = texts!("One in each line.");
const NO_LIMIT: &str = texts!("0 is no limit.");
const SECONDS: &str = texts!("Seconds.");
const SERVER_CHOOSES: &str = texts!("0 lets the server choose.");

const USER: &[Group] = &[
    (
        "",
        &[
            ("IsAdministrator", texts!("Administrator"), ""),
            ("IsDisabled", texts!("Disabled"), ""),
            ("IsHidden", texts!("Hidden on the page to sign in"), ""),
        ],
    ),
    (
        texts!("Playback"),
        &[
            ("EnableMediaPlayback", texts!("May play"), ""),
            ("EnableVideoPlaybackTranscoding", texts!("May convert video"), ""),
            ("EnableAudioPlaybackTranscoding", texts!("May convert sound"), ""),
            (
                "EnablePlaybackRemuxing",
                texts!("May repack video"),
                texts!("Another container for the same picture and sound."),
            ),
            ("EnableContentDownloading", texts!("May download"), ""),
            ("MaxActiveSessions", texts!("Devices at the same time"), NO_LIMIT),
        ],
    ),
    (
        texts!("Access"),
        &[
            // Both are one line, and so are the two about devices.
            ("EnableAllFolders", texts!("All libraries"), ""),
            ("EnabledFolders", texts!("Libraries"), ""),
            ("MaxParentalRating", texts!("Highest age rating"), ""),
            ("SyncPlayAccess", "SyncPlay", ""),
            ("EnableAllDevices", texts!("All devices"), ""),
            ("EnabledDevices", texts!("Devices"), ""),
            ("EnableRemoteAccess", texts!("May connect from other networks"), ""),
            ("BlockUnratedItems", texts!("Blocked without an age rating"), ""),
            ("AllowedTags", texts!("Only titles with these tags"), EACH),
            ("BlockedTags", texts!("No titles with these tags"), EACH),
            ("AccessSchedules", texts!("Allowed times"), ""),
        ],
    ),
    (
        texts!("Live TV"),
        &[
            ("EnableLiveTvAccess", texts!("May watch Live TV"), ""),
            ("EnableLiveTvManagement", texts!("May manage recordings"), ""),
        ],
    ),
    (
        texts!("Editing"),
        &[
            ("EnableContentDeletion", texts!("May delete titles"), ""),
            ("EnableCollectionManagement", texts!("May edit collections"), ""),
            ("EnableSubtitleManagement", texts!("May edit subtitles"), ""),
            ("EnableLyricManagement", texts!("May edit lyrics"), ""),
        ],
    ),
    (
        texts!("Other devices"),
        &[
            (
                "EnableRemoteControlOfOtherUsers",
                texts!("May control the devices of other users"),
                "",
            ),
            ("EnableSharedDeviceControl", texts!("May control shared devices"), ""),
        ],
    ),
];

const GENERAL: &[Group] = &[(
    "",
    &[
        ("ServerName", texts!("Name of the server"), ""),
        (
            "UICulture",
            texts!("Language of the server"),
            texts!("A code like en-US or de."),
        ),
        ("QuickConnectAvailable", "Quick Connect", ""),
        (
            "LibraryScanFanoutConcurrency",
            texts!("Folders scanned at the same time"),
            SERVER_CHOOSES,
        ),
        (
            "ParallelImageEncodingLimit",
            texts!("Pictures made at the same time"),
            SERVER_CHOOSES,
        ),
        ("CachePath", texts!("Folder of the cache"), ""),
        ("MetadataPath", texts!("Folder of the metadata"), ""),
    ],
)];

const DISPLAY: &[Group] = &[(
    "",
    &[
        (
            "DisplaySpecialsWithinSeasons",
            texts!("Specials within their seasons"),
            "",
        ),
        (
            "EnableExternalContentInSuggestions",
            texts!("Trailers and Live TV in suggestions"),
            "",
        ),
        ("EnableFolderView", texts!("Show the folders of the libraries"), ""),
        (
            "EnableGroupingMoviesIntoCollections",
            texts!("Movies in their collections"),
            "",
        ),
        (
            "EnableGroupingShowsIntoCollections",
            texts!("Shows in their collections"),
            "",
        ),
        (
            "UseFileCreationTimeForDateAdded",
            texts!("Date added from the file"),
            texts!("Off takes the date of the scan."),
        ),
    ],
)];

const METADATA: &[Group] = &[(
    "",
    &[
        (
            "PreferredMetadataLanguage",
            texts!("Language"),
            texts!("A code like en or de."),
        ),
        (
            "MetadataCountryCode",
            texts!("Country"),
            texts!("A code like US or DE."),
        ),
        ("ChapterImageResolution", texts!("Size of the chapter pictures"), ""),
        (
            "DummyChapterDuration",
            texts!("Length of made up chapters"),
            texts!("Seconds. 0 makes none."),
        ),
    ],
)];

const NFO: &[Group] = &[(
    "",
    &[
        (
            "SaveImagePathsInNfo",
            texts!("Paths of the pictures in the NFO files"),
            "",
        ),
        ("EnablePathSubstitution", texts!("Path substitution"), ""),
        (
            "EnableExtraThumbsDuplication",
            texts!("Copy extrafanart to extrathumbs"),
            "",
        ),
        (
            "UserId",
            texts!("User whose watched marks are saved"),
            texts!("The ID of the user."),
        ),
    ],
)];

const RESUME: &[Group] = &[
    (
        "",
        &[
            (
                "MinResumePct",
                texts!("Resume after"),
                texts!("Percent. Who stops earlier starts over."),
            ),
            (
                "MaxResumePct",
                texts!("Watched after"),
                texts!("Percent. Who stops later has seen all of it."),
            ),
            ("MinResumeDurationSeconds", texts!("Shortest video to resume"), SECONDS),
        ],
    ),
    (
        texts!("Audiobooks"),
        &[
            (
                "MinAudiobookResume",
                texts!("Resume after"),
                texts!("Minutes. Who stops earlier starts over."),
            ),
            (
                "MaxAudiobookResume",
                texts!("Heard with less than this left"),
                texts!("Minutes."),
            ),
        ],
    ),
];

const STREAMING: &[Group] = &[(
    "",
    &[(
        "RemoteClientBitrateLimit",
        texts!("Limit for devices in other networks"),
        texts!("Bits per second. 0 is no limit."),
    )],
)];

const NETWORKING: &[Group] = &[
    (
        texts!("Other networks"),
        &[
            (
                "EnableRemoteAccess",
                texts!("Let devices in other networks connect"),
                "",
            ),
            ("RemoteIPFilter", texts!("Filter for their addresses"), EACH),
            (
                "IsRemoteIPFilterBlacklist",
                texts!("The filter blocks"),
                texts!("Off lets only these addresses connect."),
            ),
        ],
    ),
    (
        texts!("Addresses"),
        &[
            ("EnableIPv4", "IPv4", ""),
            ("EnableIPv6", "IPv6", ""),
            (
                "LocalNetworkAddresses",
                texts!("Addresses that the server listens on"),
                EACH,
            ),
            ("LocalNetworkSubnets", texts!("Networks at home"), EACH),
            ("KnownProxies", texts!("Known proxies"), EACH),
            (
                "BaseUrl",
                texts!("Path in the address"),
                texts!("For a proxy, like /jellyfin."),
            ),
            (
                "EnablePublishedServerUriByRequest",
                texts!("Tell devices the address that they have asked"),
                "",
            ),
        ],
    ),
    (
        texts!("HTTPS and ports"),
        &[
            ("EnableHttps", "HTTPS", ""),
            ("RequireHttps", texts!("Only HTTPS"), ""),
            ("InternalHttpPort", texts!("HTTP port at home"), ""),
            ("InternalHttpsPort", texts!("HTTPS port at home"), ""),
            ("PublicHttpPort", texts!("HTTP port for other networks"), ""),
            ("PublicHttpsPort", texts!("HTTPS port for other networks"), ""),
        ],
    ),
];

const RECORDING: &[Group] = &[(
    "",
    &[
        ("GuideDays", texts!("Days in the guide"), ""),
        ("RecordingPath", texts!("Folder for recordings"), ""),
        ("MovieRecordingPath", texts!("Folder for recorded movies"), ""),
        ("SeriesRecordingPath", texts!("Folder for recorded shows"), ""),
        ("PrePaddingSeconds", texts!("Start earlier"), SECONDS),
        ("PostPaddingSeconds", texts!("End later"), SECONDS),
        ("SaveRecordingImages", texts!("Save pictures with the recordings"), ""),
        ("SaveRecordingNFO", texts!("Save NFO files with the recordings"), ""),
    ],
)];

const TRICKPLAY: &[Group] = &[
    (
        "",
        &[
            ("EnableHwAcceleration", texts!("Hardware decoding"), ""),
            ("EnableHwEncoding", texts!("Hardware encoding"), ""),
            (
                "EnableKeyFrameOnlyExtraction",
                texts!("Only key frames"),
                texts!("Much faster, but the times are less exact."),
            ),
            ("ScanBehavior", texts!("During a library scan"), ""),
            ("ProcessPriority", texts!("Priority"), ""),
            ("ProcessThreads", texts!("Threads"), SERVER_CHOOSES),
        ],
    ),
    (
        texts!("Pictures"),
        &[
            ("Interval", texts!("Time between two pictures"), texts!("Milliseconds.")),
            ("WidthResolutions", texts!("Widths"), EACH),
            ("TileWidth", texts!("Pictures in a row"), ""),
            ("TileHeight", texts!("Rows in a file"), ""),
            ("JpegQuality", texts!("JPEG quality"), texts!("0 to 100.")),
            (
                "Qscale",
                texts!("FFmpeg quality"),
                texts!("2 to 31. A lower number is better."),
            ),
        ],
    ),
];

const TRANSCODING: &[Group] = &[
    (
        texts!("Hardware"),
        &[
            ("HardwareAccelerationType", texts!("Hardware acceleration"), ""),
            ("HardwareDecodingCodecs", texts!("Formats for hardware decoding"), ""),
            ("EnableDecodingColorDepth10Hevc", texts!("HEVC with 10 bits"), ""),
            ("EnableDecodingColorDepth10Vp9", texts!("VP9 with 10 bits"), ""),
            ("EnableHardwareEncoding", texts!("Hardware encoding"), ""),
        ],
    ),
    (
        texts!("Video"),
        &[
            ("AllowHevcEncoding", texts!("Convert to HEVC"), ""),
            ("AllowAv1Encoding", texts!("Convert to AV1"), ""),
            ("EncoderPreset", texts!("Speed of the encoder"), ""),
            (
                "H264Crf",
                texts!("H.264 quality"),
                texts!("0 to 51. A lower number is better."),
            ),
            (
                "H265Crf",
                texts!("H.265 quality"),
                texts!("0 to 51. A lower number is better."),
            ),
            (
                "EncodingThreadCount",
                texts!("Threads"),
                texts!("-1 lets the server choose, 0 takes all."),
            ),
            (
                "EnableTonemapping",
                texts!("Tone mapping"),
                texts!("Makes SDR out of HDR."),
            ),
            (
                "EnableVppTonemapping",
                texts!("VPP tone mapping"),
                texts!("For graphics of Intel."),
            ),
        ],
    ),
    (
        texts!("Sound and subtitles"),
        &[
            ("EnableAudioVbr", texts!("Variable bitrate for sound"), ""),
            (
                "DownMixAudioBoost",
                texts!("Louder stereo from surround sound"),
                texts!("1 changes nothing."),
            ),
            (
                "EnableSubtitleExtraction",
                texts!("Extract subtitles while playing"),
                "",
            ),
        ],
    ),
    (
        texts!("Files"),
        &[
            ("EnableThrottling", texts!("Pause when far enough ahead"), ""),
            ("ThrottleDelaySeconds", texts!("Pause after"), SECONDS),
            ("EnableSegmentDeletion", texts!("Delete what was played"), ""),
            ("SegmentKeepSeconds", texts!("Keep it for"), SECONDS),
            ("TranscodingTempPath", texts!("Folder for converted video"), ""),
        ],
    ),
];

/// The options of a library. The server can have more of them, which keep the names of their fields.
const LIBRARY: &[Group] = &[
    (
        "",
        &[
            ("PathInfos", texts!("Folders on the server"), EACH),
            ("Enabled", texts!("Show the library"), ""),
            ("EnablePhotos", texts!("Show photos"), ""),
            ("EnableRealtimeMonitor", texts!("Look for changes at once"), ""),
            ("AutomaticallyAddToCollection", texts!("Make collections of movies"), ""),
            (
                "EnableAutomaticSeriesGrouping",
                texts!("One show from several folders"),
                "",
            ),
        ],
    ),
    (
        texts!("Metadata"),
        &[
            (
                "PreferredMetadataLanguage",
                texts!("Language"),
                texts!("A code like en or de."),
            ),
            (
                "MetadataCountryCode",
                texts!("Country"),
                texts!("A code like US or DE."),
            ),
            (
                "AutomaticRefreshIntervalDays",
                texts!("Refresh from the Internet"),
                texts!("Days. 0 is never."),
            ),
            ("SaveLocalMetadata", texts!("Save pictures next to the files"), ""),
            ("EnableEmbeddedTitles", texts!("Titles from the files"), ""),
            (
                "EnableEmbeddedExtrasTitles",
                texts!("Titles of extras from the files"),
                "",
            ),
            (
                "EnableEmbeddedEpisodeInfos",
                texts!("Episode numbers from the files"),
                "",
            ),
            ("SeasonZeroDisplayName", texts!("Name of the season with specials"), ""),
            ("MetadataSavers", texts!("Formats for metadata next to the files"), EACH),
            (
                "LocalMetadataReaderOrder",
                texts!("Order for reading metadata files"),
                EACH,
            ),
            (
                "DisabledLocalMetadataReaders",
                texts!("Metadata files that are not read"),
                EACH,
            ),
        ],
    ),
    (
        texts!("Pictures"),
        &[
            ("EnableTrickplayImageExtraction", texts!("Trickplay pictures"), ""),
            (
                "ExtractTrickplayImagesDuringLibraryScan",
                texts!("Make trickplay pictures during a scan"),
                "",
            ),
            (
                "SaveTrickplayWithMedia",
                texts!("Save trickplay pictures next to the files"),
                "",
            ),
            ("EnableChapterImageExtraction", texts!("Chapter pictures"), ""),
            (
                "ExtractChapterImagesDuringLibraryScan",
                texts!("Make chapter pictures during a scan"),
                "",
            ),
        ],
    ),
    (
        texts!("Subtitles"),
        &[
            ("AllowEmbeddedSubtitles", texts!("Subtitles in the files"), ""),
            ("SaveSubtitlesWithMedia", texts!("Save subtitles next to the files"), ""),
            (
                "RequirePerfectSubtitleMatch",
                texts!("Only subtitles that fit the file"),
                "",
            ),
            (
                "SkipSubtitlesIfEmbeddedSubtitlesPresent",
                texts!("None if the file has some"),
                "",
            ),
            (
                "SkipSubtitlesIfAudioTrackMatches",
                texts!("None if the sound has the language"),
                "",
            ),
            ("SubtitleDownloadLanguages", texts!("Languages to download"), EACH),
            ("SubtitleFetcherOrder", texts!("Order of the providers"), EACH),
            ("DisabledSubtitleFetchers", texts!("Providers that are off"), EACH),
        ],
    ),
    (
        texts!("Music"),
        &[
            ("EnableLUFSScan", texts!("Measure the loudness"), ""),
            ("SaveLyricsWithMedia", texts!("Save lyrics next to the files"), ""),
            ("LyricFetcherOrder", texts!("Order of the lyrics providers"), EACH),
            ("DisabledLyricFetchers", texts!("Lyrics providers that are off"), EACH),
            (
                "PreferNonstandardArtistsTag",
                texts!("Artists from the tag ARTISTS"),
                "",
            ),
            ("UseCustomTagDelimiters", texts!("Split tags at these signs"), ""),
            ("CustomTagDelimiters", texts!("Signs"), EACH),
            ("DelimiterWhitelist", texts!("Names that stay whole"), EACH),
        ],
    ),
    (
        texts!("Intros and credits"),
        &[
            ("MediaSegmentProviderOrder", texts!("Order of the providers"), EACH),
            ("DisabledMediaSegmentProviders", texts!("Providers that are off"), EACH),
        ],
    ),
];

/// A tuner and a guide provider.
const SOURCE: &[Group] = &[(
    "",
    &[
        ("Type", texts!("Type"), ""),
        ("FriendlyName", texts!("Name"), ""),
        ("Url", texts!("Address or file"), ""),
        ("Path", texts!("Address or file"), ""),
        ("Username", texts!("User name"), ""),
        ("Password", texts!("Password"), ""),
        ("ZipCode", texts!("Postal code"), ""),
        ("Country", texts!("Country"), ""),
        ("Lineup", texts!("Lineup"), ""),
        ("TunerCount", texts!("Streams at the same time"), NO_LIMIT),
        (
            "FallbackMaxStreamingBitrate",
            texts!("Bitrate if the source names none"),
            texts!("Bits per second."),
        ),
        ("UserAgent", texts!("User agent"), ""),
        ("ImportFavoritesOnly", texts!("Only favorite channels"), ""),
        ("AllowStreamSharing", texts!("Share a stream between devices"), ""),
        ("EnableStreamLooping", texts!("Repeat a stream that ends"), ""),
        ("AllowHWTranscoding", texts!("The tuner may convert"), ""),
        ("AllowFmp4TranscodingContainer", texts!("Allow fMP4"), ""),
        ("IgnoreDts", texts!("Ignore the DTS of the stream"), ""),
        ("ReadAtNativeFramerate", texts!("Read at the speed of the video"), ""),
        ("EnableAllTuners", texts!("For all tuners"), ""),
        ("EnabledTuners", texts!("For these tuners"), EACH),
        ("NewsCategories", texts!("Categories for news"), EACH),
        ("SportsCategories", texts!("Categories for sports"), EACH),
        ("KidsCategories", texts!("Categories for children"), EACH),
        ("MovieCategories", texts!("Categories for movies"), EACH),
        ("MoviePrefix", texts!("Text before the name of a movie"), ""),
    ],
)];

const NEW: &[Group] = &[(
    "",
    &[
        ("Name", texts!("Name"), ""),
        ("Password", texts!("Password"), ""),
        ("Type", texts!("Type"), ""),
        ("Path", texts!("Folder on the server"), ""),
        ("CustomName", texts!("Name"), ""),
    ],
)];

/// The groups of a section of the administration. "Users" are the rights of one of them.
pub(super) fn groups(section: &str) -> &'static [Group] {
    match section {
        "Users" => USER,
        "General" => GENERAL,
        "Display" => DISPLAY,
        "Metadata" => METADATA,
        "NFO" => NFO,
        "Resume" => RESUME,
        "Streaming" => STREAMING,
        "Networking" => NETWORKING,
        "Recording settings" => RECORDING,
        "Trickplay" => TRICKPLAY,
        "Transcoding" => TRANSCODING,
        "Library" => LIBRARY,
        "Source" => SOURCE,
        "New" => NEW,
        _ => &[],
    }
}

/// Whether it is known what a list has. Then these are texts, also when it is empty.
pub(super) fn has_texts(key: &str) -> bool {
    let all = [
        USER,
        GENERAL,
        DISPLAY,
        METADATA,
        NFO,
        RESUME,
        STREAMING,
        NETWORKING,
        RECORDING,
        TRICKPLAY,
        TRANSCODING,
        LIBRARY,
        SOURCE,
    ];
    let mut groups = all.into_iter().flatten();
    groups.any(|(_, fields)| fields.iter().any(|(own, ..)| *own == key))
}

/// The values of a field that has only these, each with its name. A format or a brand has the same name everywhere.
pub(super) fn values(key: &str) -> &'static [(&'static str, &'static str)] {
    match key {
        "HardwareAccelerationType" => &[
            ("none", texts!("None")),
            ("amf", "AMD AMF"),
            ("nvenc", "NVIDIA NVENC"),
            ("qsv", "QSV"),
            ("vaapi", "VAAPI"),
            ("videotoolbox", "Apple VideoToolbox"),
            ("v4l2m2m", "Video4Linux2"),
            ("rkmpp", "RKMPP"),
        ],
        "HardwareDecodingCodecs" => &[
            ("h264", "H.264"),
            ("hevc", "HEVC"),
            ("mpeg2video", "MPEG2"),
            ("vc1", "VC1"),
            ("vp8", "VP8"),
            ("vp9", "VP9"),
            ("av1", "AV1"),
        ],
        "EncoderPreset" => &[
            ("auto", texts!("Auto")),
            ("veryslow", "veryslow"),
            ("slower", "slower"),
            ("slow", "slow"),
            ("medium", "medium"),
            ("fast", "fast"),
            ("faster", "faster"),
            ("veryfast", "veryfast"),
            ("superfast", "superfast"),
            ("ultrafast", "ultrafast"),
        ],
        "ProcessPriority" => &[
            ("High", texts!("High")),
            ("AboveNormal", texts!("Above normal")),
            ("Normal", texts!("Normal")),
            ("BelowNormal", texts!("Below normal")),
            ("Idle", texts!("Only when nothing else runs")),
        ],
        "ScanBehavior" => &[
            ("NonBlocking", texts!("Make the pictures meanwhile")),
            ("Blocking", texts!("Wait for the pictures")),
        ],
        "ChapterImageResolution" => &[
            ("MatchSource", texts!("Like the video")),
            ("P144", "144p"),
            ("P240", "240p"),
            ("P360", "360p"),
            ("P480", "480p"),
            ("P720", "720p"),
            ("P1080", "1080p"),
            ("P1440", "1440p"),
            ("P2160", "2160p"),
        ],
        "AllowEmbeddedSubtitles" => &[
            ("AllowAll", texts!("All")),
            ("AllowText", texts!("Only text")),
            ("AllowImage", texts!("Only pictures")),
            ("AllowNone", texts!("None")),
        ],
        _ => &[],
    }
}

/// "EnableRealtimeMonitor" as "Enable realtime monitor", for a field that only the server or a plugin knows.
pub(super) fn plain(key: &str) -> String {
    let mut text = String::new();
    let mut letters = key.chars().peekable();
    while let Some(letter) = letters.next() {
        let is_start =
            letter.is_uppercase() && text.ends_with(|last: char| last.is_lowercase() || last.is_ascii_digit());
        if is_start {
            text.push(' ');
        }
        // A short name like "URL" keeps its letters.
        let is_word = letters.peek().is_some_and(|next| next.is_lowercase());
        if is_start && is_word {
            text.extend(letter.to_lowercase());
        } else {
            text.push(letter);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{groups, has_texts, plain, values};
    use crate::admin::fields_of;

    const FORMS: [&str; 11] = [
        "Users",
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
    ];

    #[test]
    fn a_phone_has_every_setting_of_the_desktop() {
        for section in FORMS {
            let own = groups(section).iter().flat_map(|(_, fields)| fields.iter());
            let mut own: Vec<_> = own.map(|(key, ..)| *key).collect();
            let mut desktop = fields_of(section).to_vec();
            own.sort_unstable();
            desktop.sort_unstable();
            assert!(!own.is_empty());
            assert_eq!(own, desktop, "{section}");
        }
    }

    #[test]
    fn a_list_of_values_has_the_one_that_a_new_server_has() {
        for (key, value) in [
            ("HardwareAccelerationType", "none"),
            ("HardwareDecodingCodecs", "vp9"),
            ("EncoderPreset", "auto"),
            ("ProcessPriority", "BelowNormal"),
            ("ScanBehavior", "NonBlocking"),
            ("ChapterImageResolution", "MatchSource"),
            ("AllowEmbeddedSubtitles", "AllowAll"),
        ] {
            assert!(values(key).iter().any(|(own, _)| *own == value), "{key}");
        }
        assert!(values("ServerName").is_empty());
    }

    #[test]
    fn a_setting_that_does_nothing_is_left_out() {
        let mut fields = groups("Library").iter().flat_map(|(_, fields)| fields.iter());
        assert!(!fields.any(|(key, ..)| *key == "EnableInternetProviders"));
    }

    #[test]
    fn a_list_of_a_library_or_a_guide_has_texts() {
        for key in [
            "EnabledTuners",
            "CustomTagDelimiters",
            "MetadataSavers",
            "DisabledLocalMetadataReaders",
            "LocalMetadataReaderOrder",
            "DisabledSubtitleFetchers",
            "SubtitleFetcherOrder",
            "SubtitleDownloadLanguages",
            "DisabledMediaSegmentProviders",
            "MediaSegmentProviderOrder",
            "DisabledLyricFetchers",
            "LyricFetcherOrder",
        ] {
            assert!(has_texts(key), "{key}");
        }
        for key in ["ChannelMappings", "TypeOptions", "Rules"] {
            assert!(!has_texts(key), "{key}");
        }
    }

    #[test]
    fn a_field_without_a_name_can_be_read() {
        for (key, text) in [
            ("EnableRealtimeMonitor", "Enable realtime monitor"),
            ("TmdbApiKey", "Tmdb api key"),
            ("RepositoryUrl", "Repository url"),
            ("DownloadURL", "Download URL"),
            ("Port", "Port"),
        ] {
            assert_eq!(plain(key), text);
        }
    }
}
