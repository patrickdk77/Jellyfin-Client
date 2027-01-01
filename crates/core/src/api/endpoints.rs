use std::collections::BTreeSet;

use serde_json::{Value, json};
use ureq::http::Method;
use url::Url;

use super::*;

/// `Trickplay` is not here, because the server needs as long for it as for the rest of a list.
const FIELDS: &str = "Overview,Genres,Tags,Studios,PrimaryImageAspectRatio,DateCreated,OriginalTitle,SortName,ParentId,ChildCount,RecursiveItemCount,ProviderIds,ChannelInfo,CanDelete,Width,Height";

/// `FIELDS` without the ones for which the server counts titles.
fn light_fields() -> String {
    FIELDS.replace("ChildCount,RecursiveItemCount,", "")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stream {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemsQuery {
    pub parent_id: Option<String>,
    pub ids: Vec<String>,
    pub types: Vec<String>,
    pub exclude_types: Vec<String>,
    pub media_types: Vec<String>,
    pub sort_by: Vec<String>,
    pub descending: bool,
    pub filters: Vec<String>,
    pub genres: Vec<String>,
    pub genre_ids: Vec<String>,
    pub years: Vec<i32>,
    pub tags: Vec<String>,
    pub official_ratings: Vec<String>,
    pub studio_ids: Vec<String>,
    pub person_ids: Vec<String>,
    pub artist_ids: Vec<String>,
    pub album_artist_ids: Vec<String>,
    pub search: Option<String>,
    pub name_starts_with: Option<String>,
    pub name_less_than: Option<String>,
    pub recursive: bool,
    pub start: usize,
    pub limit: Option<usize>,
    pub extra: Vec<(String, String)>,
    /// Without the marks of the user and the number of titles in each one. For a list of shows the server needs ten
    /// times as long with them.
    pub is_light: bool,
}

impl ItemsQuery {
    fn pairs(&self) -> Vec<(&str, String)> {
        let years: Vec<_> = self.years.iter().map(i32::to_string).collect();
        // This count takes the server long for a playlist, and nobody asks for it. `ChildCount` has the titles in it.
        let fields = match self.types.as_slice() {
            _ if self.is_light => light_fields(),
            [kind] if kind == "Playlist" => FIELDS.replace("RecursiveItemCount,", ""),
            _ => FIELDS.to_owned(),
        };
        let mut pairs = vec![("fields", fields), ("enableTotalRecordCount", "true".to_owned())];
        for (key, values, separator) in [
            ("ids", &self.ids, ","),
            ("includeItemTypes", &self.types, ","),
            ("excludeItemTypes", &self.exclude_types, ","),
            ("mediaTypes", &self.media_types, ","),
            ("sortBy", &self.sort_by, ","),
            ("filters", &self.filters, ","),
            ("genres", &self.genres, "|"),
            ("genreIds", &self.genre_ids, ","),
            ("years", &years, ","),
            ("tags", &self.tags, "|"),
            ("officialRatings", &self.official_ratings, "|"),
            ("studioIds", &self.studio_ids, ","),
            ("personIds", &self.person_ids, ","),
            ("artistIds", &self.artist_ids, ","),
            ("albumArtistIds", &self.album_artist_ids, ","),
        ] {
            if !values.is_empty() {
                pairs.push((key, values.join(separator)));
            }
        }
        for (key, value) in [
            ("parentId", &self.parent_id),
            ("searchTerm", &self.search),
            ("nameStartsWith", &self.name_starts_with),
            ("nameLessThan", &self.name_less_than),
        ] {
            if let Some(value) = value {
                pairs.push((key, value.clone()));
            }
        }
        if !self.sort_by.is_empty() {
            let order = if self.descending { "Descending" } else { "Ascending" };
            // Folders come first in both directions.
            let has_folders = self.sort_by[0] == "IsFolder";
            pairs.push((
                "sortOrder",
                if has_folders { "Ascending," } else { "" }.to_owned() + order,
            ));
        }
        if self.recursive {
            pairs.push(("recursive", "true".to_owned()));
        }
        if self.start > 0 {
            pairs.push(("startIndex", self.start.to_string()));
        }
        if let Some(limit) = self.limit {
            pairs.push(("limit", limit.to_string()));
        }
        if self.is_light {
            pairs.push(("enableUserData", "false".to_owned()));
        }
        pairs.extend(self.extra.iter().map(|(key, value)| (key.as_str(), value.clone())));
        pairs
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageKind {
    Primary,
    Art,
    Backdrop,
    Banner,
    Logo,
    Thumb,
    Disc,
    Box,
    BoxRear,
    Menu,
    Screenshot,
    Chapter,
    Profile,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ImageOptions {
    pub tag: Option<String>,
    pub index: Option<u32>,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub fill_width: Option<u32>,
    pub fill_height: Option<u32>,
    pub quality: Option<u32>,
    pub format: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrickplayTile {
    pub url: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaybackRequest {
    pub media_source_id: Option<String>,
    pub start_ticks: i64,
    pub audio_stream_index: Option<i32>,
    pub subtitle_stream_index: Option<i32>,
    pub max_bitrate: Option<u64>,
    pub transcode: BTreeSet<String>,
    /// The user has chosen a speed, so the server converts the video.
    pub is_converted: bool,
    pub force_transcode: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedStream {
    pub url: String,
    pub method: PlayMethod,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalSubtitle {
    pub index: i32,
    pub url: String,
    pub title: String,
    pub language: String,
}

pub fn device_profile(max_bitrate: Option<u64>, is_converted: bool, transcode: &BTreeSet<String>) -> Value {
    let mut video = json!({ "Type": "Video" });
    let codecs: Vec<_> = ["hevc", "av1"].into_iter().filter(|c| transcode.contains(*c)).collect();
    if !codecs.is_empty() {
        video["VideoCodec"] = format!("-{}", codecs.join(",")).into();
    }
    let limits: Vec<_> = [
        ("h264-10bit", Some("h264"), "LessThanEqual", "VideoBitDepth", "8"),
        ("1080p", None, "LessThanEqual", "Width", "1920"),
        ("hdr", None, "EqualsAny", "VideoRangeType", "SDR|DOVIWithSDR"),
        (
            "dolby-vision",
            None,
            "EqualsAny",
            "VideoRangeType",
            "SDR|HDR10|HDR10Plus|HLG",
        ),
    ]
    .into_iter()
    .filter(|(rule, ..)| transcode.contains(*rule))
    .map(|(_, codec, condition, property, value)| {
        json!({
            "Type": "Video", "Codec": codec,
            "Conditions": [{ "Condition": condition, "Property": property, "Value": value, "IsRequired": false }]
        })
    })
    .collect();
    let never_sent_as_a_file = ["mov_text", "dvdsub", "dvbsub"];
    let subtitles: Vec<_> = [
        "srt", "subrip", "ass", "ssa", "vtt", "webvtt", "sub", "microdvd", "smi", "ttml", "mov_text", "pgs", "pgssub",
        "dvdsub", "dvbsub", "xsub",
    ]
    .iter()
    .flat_map(|format| ["Embed", "External"].map(|method| (*format, method)))
    .filter(|(format, method)| *method == "Embed" || !is_converted || !never_sent_as_a_file.contains(format))
    .map(|(format, method)| json!({ "Format": format, "Method": method }))
    .collect();
    json!({
        "Name": "mpv",
        "MaxStreamingBitrate": max_bitrate.unwrap_or(1_000_000_000),
        "MaxStaticBitrate": max_bitrate.unwrap_or(1_000_000_000),
        "MusicStreamingTranscodingBitrate": 1_280_000,
        "DirectPlayProfiles": [video, { "Type": "Audio" }, { "Type": "Photo" }],
        "TranscodingProfiles": [
            {
                "Type": "Video", "Context": "Streaming", "Protocol": "hls", "Container": "ts",
                "VideoCodec": if transcode.contains("hevc") { "h264,mpeg4,mpeg2video" } else { "h264,hevc,mpeg4,mpeg2video" },
                "AudioCodec": "aac,mp3,ac3,eac3,opus,flac",
                "MaxAudioChannels": "8", "MinSegments": 1, "BreakOnNonKeyFrames": true
            },
            {
                "Type": "Audio", "Context": "Streaming", "Protocol": "http", "Container": "mp3",
                "AudioCodec": "mp3", "MaxAudioChannels": "2"
            },
            { "Type": "Photo", "Container": "jpeg" }
        ],
        "ContainerProfiles": [],
        "CodecProfiles": limits,
        "SubtitleProfiles": subtitles
    })
}

impl Client {
    pub fn public_info(&self) -> Result<PublicInfo> {
        self.get("System/Info/Public", &[])
    }

    pub fn public_users(&self) -> Result<Vec<User>> {
        self.get("Users/Public", &[])
    }

    fn sign_in(&self, path: &str, body: &Value) -> Result<User> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Answer {
            user: User,
            access_token: String,
        }
        self.set_session(None);
        let Answer {
            user,
            access_token: token,
        } = self.post(path, &[], Some(body))?;
        self.set_session(Some(Session {
            user_id: user.id.clone(),
            user_name: user.name.clone(),
            token,
        }));
        Ok(user)
    }

    pub fn login(&self, user_name: &str, password: &str) -> Result<User> {
        self.sign_in(
            "Users/AuthenticateByName",
            &json!({ "Username": user_name, "Pw": password }),
        )
    }

    pub fn forgot_password(&self, user_name: &str) -> Result<ForgotPassword> {
        self.post(
            "Users/ForgotPassword",
            &[],
            Some(&json!({ "EnteredUsername": user_name })),
        )
    }

    pub fn redeem_password_pin(&self, pin: &str) -> Result<Value> {
        self.post("Users/ForgotPassword/Pin", &[], Some(&json!({ "Pin": pin })))
    }

    pub fn quick_connect_enabled(&self) -> Result<bool> {
        self.get("QuickConnect/Enabled", &[])
    }

    pub fn quick_connect_start(&self) -> Result<QuickConnect> {
        self.post("QuickConnect/Initiate", &[], None)
    }

    /// The page of Jellyfin Web that approves the code.
    pub fn quick_connect_url(&self, code: &str) -> String {
        format!("{}web/#/quickconnect?code={code}", self.base_url())
    }

    pub fn quick_connect_poll(&self, secret: &str) -> Result<QuickConnect> {
        self.get("QuickConnect/Connect", &[("secret", secret)])
    }

    pub fn quick_connect_login(&self, secret: &str) -> Result<User> {
        self.sign_in("Users/AuthenticateWithQuickConnect", &json!({ "Secret": secret }))
    }

    pub fn quick_connect_approve(&self, code: &str) -> Result<bool> {
        self.post(
            "QuickConnect/Authorize",
            &[("code", code), ("userId", &self.user_id()?)],
            None,
        )
    }

    pub fn restore(&self, session: Session) -> Result<User> {
        self.set_session(Some(session));
        self.me().inspect_err(|error| {
            if *error == Error::Unauthorized {
                self.set_session(None);
            }
        })
    }

    pub fn logout(&self) -> Result<()> {
        let result = self.call(Method::POST, "Sessions/Logout", &[], None);
        self.set_session(None);
        match result {
            Err(Error::Unauthorized) => Ok(()),
            other => other.map(drop),
        }
    }

    pub fn me(&self) -> Result<User> {
        self.get("Users/Me", &[])
    }

    pub fn views(&self) -> Result<Vec<Item>> {
        Ok(self
            .get::<ItemsPage>("UserViews", &[("userId", &self.user_id()?)])?
            .items)
    }

    pub fn all_views(&self) -> Result<Vec<Item>> {
        let query = [("userId", self.user_id()?), ("includeHidden", "true".into())];
        let query = query.each_ref().map(|(key, value)| (*key, value.as_str()));
        Ok(self.get::<ItemsPage>("UserViews", &query)?.items)
    }

    pub fn edit_user_configuration(&self, edit: impl FnOnce(&mut serde_json::Map<String, Value>)) -> Result<()> {
        let _editing = self.inner.editing.lock();
        let user = self.user_id()?;
        let mut me: Value = self.get("Users/Me", &[])?;
        let configuration = me.get_mut("Configuration").and_then(Value::as_object_mut);
        edit(configuration.ok_or_else(|| Error::Unreadable(t!("Missing user configuration").into()))?);
        let body = Some(&me["Configuration"]);
        self.call(Method::POST, "Users/Configuration", &[("userId", &user)], body)
            .map(drop)
    }

    pub fn language_code(&self, language: &str) -> Result<String> {
        let cultures: Vec<Value> = self.get("Localization/Cultures", &[])?;
        let culture = cultures.iter().find(|c| c["TwoLetterISOLanguageName"] == language);
        let code = culture.and_then(|c| c["ThreeLetterISOLanguageName"].as_str());
        Ok(code.unwrap_or(language).to_owned())
    }

    pub fn resume(&self, media_type: &str, limit: usize) -> Result<Vec<Item>> {
        let (user, limit) = (self.user_id()?, limit.to_string());
        let query = [
            ("userId", user.as_str()),
            ("mediaTypes", media_type),
            ("limit", &limit),
            ("fields", FIELDS),
            ("enableTotalRecordCount", "false"),
        ];
        Ok(self.get::<ItemsPage>("UserItems/Resume", &query)?.items)
    }

    pub fn next_up(&self, series_id: Option<&str>, limit: usize, more: &[(String, String)]) -> Result<Vec<Item>> {
        let (user, limit) = (self.user_id()?, limit.to_string());
        let mut query = vec![
            ("userId", user.as_str()),
            ("limit", &limit),
            ("fields", FIELDS),
            ("enableTotalRecordCount", "false"),
        ];
        query.extend(series_id.map(|id| ("seriesId", id)));
        query.extend(more.iter().map(|(key, value)| (key.as_str(), value.as_str())));
        Ok(self.get::<ItemsPage>("Shows/NextUp", &query)?.items)
    }

    /// The episodes of a library or a show, the newest ones on the server first. They only have what says which ones they
    /// are and when they came.
    pub fn newest_episodes(&self, parent_id: &str, limit: Option<usize>) -> Result<Vec<Item>> {
        let (user, limit) = (self.user_id()?, limit.map(|limit| limit.to_string()));
        let mut query = vec![
            ("userId", user.as_str()),
            ("parentId", parent_id),
            ("includeItemTypes", "Episode"),
            ("recursive", "true"),
            ("isMissing", "false"),
            ("sortBy", "DateCreated"),
            ("sortOrder", "Descending"),
            ("fields", "DateCreated"),
            ("enableImages", "false"),
            ("enableUserData", "false"),
            ("enableTotalRecordCount", "false"),
        ];
        query.extend(limit.as_deref().map(|limit| ("limit", limit)));
        Ok(self.get::<ItemsPage>("Items", &query)?.items)
    }

    /// See `ItemsQuery::is_light`.
    pub fn latest(&self, view_id: &str, limit: usize, is_light: bool) -> Result<Vec<Item>> {
        let (user, limit) = (self.user_id()?, limit.to_string());
        let fields = if is_light { light_fields() } else { FIELDS.to_owned() };
        let mut query = vec![
            ("userId", user.as_str()),
            ("parentId", view_id),
            ("limit", &limit),
            ("fields", &fields),
        ];
        query.extend(is_light.then_some(("enableUserData", "false")));
        self.get("Items/Latest", &query)
    }

    pub fn page(&self, path: &str, query: &ItemsQuery) -> Result<ItemsPage> {
        let user = self.user_id()?;
        let pairs = query.pairs();
        let mut pairs: Vec<_> = pairs.iter().map(|(key, value)| (*key, value.as_str())).collect();
        pairs.push(("userId", &user));
        self.get(path, &pairs)
    }

    pub fn items(&self, query: &ItemsQuery) -> Result<ItemsPage> {
        self.page("Items", query)
    }

    /// Titles by their ids, with their versions and tracks.
    pub fn items_with_sources(&self, ids: &[String]) -> Result<ItemsPage> {
        let query = [
            ("userId", self.user_id()?),
            ("ids", ids.join(",")),
            ("fields", "MediaSources".to_owned()),
        ];
        self.get("Items", &query.each_ref().map(|(key, value)| (*key, value.as_str())))
    }

    pub fn library_filters(&self, id: &str, kind: Option<&str>) -> Result<[Vec<(String, String)>; 7]> {
        let user = self.user_id()?;
        let mut query = vec![("parentId", id), ("userId", &user)];
        query.extend(kind.map(|kind| ("includeItemTypes", kind)));
        let mut filters: Value = self.get("Items/Filters", &query)?;
        let studios: Value = self.get("Studios", &query)?;
        filters["Studios"] = studios["Items"].clone();
        if kind.is_some() {
            let languages: Value = self.get("Items/Filters2", &query)?;
            for key in ["AudioLanguages", "SubtitleLanguages"] {
                filters[key] = languages[key].clone();
            }
        }
        Ok([
            "Genres",
            "Years",
            "OfficialRatings",
            "Tags",
            "Studios",
            "AudioLanguages",
            "SubtitleLanguages",
        ]
        .map(|key| {
            filters[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|value| match value {
                    Value::String(text) => Some((text.clone(), text.clone())),
                    Value::Number(year) => Some((year.to_string(), year.to_string())),
                    _ => {
                        let name = value["Name"].as_str()?;
                        Some((value["Value"].as_str().unwrap_or(name).to_owned(), name.to_owned()))
                    }
                })
                .collect()
        }))
    }

    pub fn item(&self, id: &str) -> Result<Item> {
        self.get(&format!("Items/{id}"), &[("userId", &self.user_id()?)])
    }

    pub fn ancestors(&self, id: &str) -> Result<Vec<Item>> {
        self.get(&format!("Items/{id}/Ancestors"), &[("userId", &self.user_id()?)])
    }

    /// See `ItemsQuery::is_light`.
    pub fn seasons(&self, series_id: &str, is_light: bool) -> Result<Vec<Item>> {
        let (user, fields) = (
            self.user_id()?,
            if is_light { light_fields() } else { FIELDS.to_owned() },
        );
        let mut query = vec![("userId", user.as_str()), ("fields", fields.as_str())];
        query.extend(is_light.then_some(("enableUserData", "false")));
        Ok(self
            .get::<ItemsPage>(&format!("Shows/{series_id}/Seasons"), &query)?
            .items)
    }

    pub fn episodes(&self, series_id: &str, season_id: Option<&str>) -> Result<Vec<Item>> {
        let user = self.user_id()?;
        let mut query = vec![("userId", user.as_str()), ("fields", FIELDS)];
        query.extend(season_id.map(|id| ("seasonId", id)));
        Ok(self
            .get::<ItemsPage>(&format!("Shows/{series_id}/Episodes"), &query)?
            .items)
    }

    /// The first episode of the first season, without the specials.
    pub fn first_episode(&self, series_id: &str) -> Result<Option<Item>> {
        let query = [
            ("userId", self.user_id()?),
            ("season", "1".to_owned()),
            ("limit", "1".to_owned()),
            ("fields", FIELDS.to_owned()),
        ];
        let query = query.each_ref().map(|(key, value)| (*key, value.as_str()));
        let page: ItemsPage = self.get(&format!("Shows/{series_id}/Episodes"), &query)?;
        Ok(page.items.into_iter().next())
    }

    /// The people of a film are a long list, so only books come with them. These say who has written them.
    pub fn similar(&self, id: &str, limit: usize, with_people: bool) -> Result<Vec<Item>> {
        let people = if with_people { ",People" } else { "" };
        let query = [
            ("userId", self.user_id()?),
            ("limit", limit.to_string()),
            ("fields", format!("{FIELDS}{people}")),
        ];
        let query = query.each_ref().map(|(key, value)| (*key, value.as_str()));
        Ok(self.get::<ItemsPage>(&format!("Items/{id}/Similar"), &query)?.items)
    }

    pub fn people(&self, query: &ItemsQuery) -> Result<ItemsPage> {
        self.page("Persons", query)
    }

    pub fn items_by_person(&self, person_id: &str, is_light: bool) -> Result<ItemsPage> {
        self.items(&ItemsQuery {
            is_light,
            person_ids: vec![person_id.to_owned()],
            types: ["Movie", "Series", "Episode", "MusicVideo"].map(str::to_owned).to_vec(),
            sort_by: ["PremiereDate", "SortName"].map(str::to_owned).to_vec(),
            descending: true,
            recursive: true,
            ..Default::default()
        })
    }

    pub fn genres(&self, query: &ItemsQuery) -> Result<ItemsPage> {
        self.page("Genres", query)
    }

    pub fn music_genres(&self, query: &ItemsQuery) -> Result<ItemsPage> {
        self.page("MusicGenres", query)
    }

    pub fn studios(&self, query: &ItemsQuery) -> Result<ItemsPage> {
        self.page("Studios", query)
    }

    pub fn item_collections(&self, id: &str) -> Result<Vec<Item>> {
        let user = self.user_id()?;
        let edits = self.inner.collection_edits.load(Ordering::Acquire);
        let is_good = |index: &CollectionIndex| {
            index.user == user && index.edits == edits && index.created.elapsed() < Duration::from_secs(900)
        };
        let known = || self.inner.collections.load_full().filter(|index| is_good(index));
        let of = |index: &CollectionIndex| index.items.get(id).cloned().unwrap_or_default();
        if let Some(index) = known() {
            return Ok(of(&index));
        }
        match self.page(&format!("Items/{id}/Collections"), &ItemsQuery::default()) {
            Ok(page) => return Ok(page.items),
            Err(Error::NotFound) => {}
            Err(err) => return Err(err),
        }
        let mut unfinished = self.inner.unfinished.lock().unwrap();
        if let Some(index) = known() {
            return Ok(of(&index));
        }
        let mut index = match unfinished.take().filter(is_good) {
            Some(index) => index,
            None => CollectionIndex {
                user: user.clone(),
                edits,
                created: std::time::Instant::now(),
                items: Default::default(),
                // The last one is taken first.
                left: self
                    .collections(&ItemsQuery::default())?
                    .items
                    .into_iter()
                    .rev()
                    .collect(),
            },
        };
        while let Some(collection) = index.left.last() {
            let children: Result<ItemsPage> = self.get(
                "Items",
                &[
                    ("parentId", &collection.id),
                    ("userId", &index.user),
                    ("enableImages", "false"),
                    ("enableUserData", "false"),
                    ("enableTotalRecordCount", "false"),
                ],
            );
            let children = match children {
                Ok(children) => children.items,
                Err(error) => {
                    *unfinished = Some(index);
                    return Err(error);
                }
            };
            let collection = index.left.pop().unwrap();
            for child in children {
                index
                    .items
                    .entry(child.id.clone())
                    .or_default()
                    .push(collection.clone());
            }
        }
        let result = of(&index);
        self.inner.collections.store(Some(Arc::new(index)));
        Ok(result)
    }

    pub fn collections(&self, query: &ItemsQuery) -> Result<ItemsPage> {
        self.items(&ItemsQuery {
            types: vec!["BoxSet".to_owned()],
            recursive: true,
            ..query.clone()
        })
    }

    /// The header that opens an address, for a program that downloads it itself. Another host must not get the token.
    pub fn header_for(&self, url: &Url) -> Option<String> {
        self.owns(url).then(|| self.authorization())
    }

    /// How many bytes the file of a title has. The server tells it for videos and songs only, and has no HEAD for a file.
    pub fn file_size(&self, id: &str) -> Result<Option<u64>> {
        let url = self.resolve(&format!("Items/{id}/File"))?;
        let (_, mut response) = self.follow(&Method::GET, url, None, true, Some(""))?;
        check(&mut response)?;
        Ok(response.body().content_length())
    }

    /// The address that the file came from after all redirects, its type and its content.
    pub fn download(&self, item: &Item) -> Result<(Url, String, impl std::io::Read + use<>)> {
        let url = self.resolve(&format!("Items/{}/Download", item.id))?;
        let (url, mut response) = self.follow(&Method::GET, url, None, true, Some(""))?;
        check(&mut response)?;
        let extension = response
            .headers()
            .get("content-disposition")
            .and_then(|value| value.to_str().ok())
            .and_then(|header| {
                header
                    .split(';')
                    .filter_map(|part| part.trim().split_once('='))
                    .find(|(key, _)| key.eq_ignore_ascii_case("filename") || key.eq_ignore_ascii_case("filename*"))
            })
            .and_then(|(_, name)| name.trim_matches('"').rsplit_once('.').map(|(_, ext)| ext))
            .or_else(|| item.raw.get("Container")?.as_str())
            .or_else(|| item.media_sources.first().map(|s| s.container.as_str()))
            .map(str::to_ascii_lowercase)
            .filter(|ext| {
                matches!(
                    ext.as_str(),
                    "mkv"
                        | "mp4"
                        | "avi"
                        | "mov"
                        | "webm"
                        | "m4v"
                        | "ts"
                        | "m2ts"
                        | "wmv"
                        | "mpg"
                        | "mpeg"
                        | "flv"
                        | "ogv"
                        | "vob"
                        | "mts"
                        | "3gp"
                        | "asf"
                        | "divx"
                        | "mxf"
                        | "mp3"
                        | "flac"
                        | "m4a"
                        | "m4b"
                        | "aac"
                        | "ogg"
                        | "opus"
                        | "wav"
                        | "wma"
                        | "jpg"
                        | "jpeg"
                        | "png"
                        | "gif"
                        | "webp"
                        | "bmp"
                        | "tif"
                        | "tiff"
                        | "heic"
                        | "avif"
                        | "epub"
                        | "pdf"
                        | "cbz"
                        | "cbr"
                        | "cb7"
                        | "cbt"
                        | "mobi"
                        | "azw"
                        | "azw3"
                )
            })
            .unwrap_or_else(|| "bin".into());
        Ok((url, extension, response.into_body().into_reader()))
    }

    pub fn playlists(&self) -> Result<Vec<Item>> {
        let query = ItemsQuery {
            types: vec!["Playlist".to_owned()],
            sort_by: vec!["SortName".to_owned()],
            recursive: true,
            ..Default::default()
        };
        Ok(self.items(&query)?.items)
    }

    pub fn playlist_items(&self, playlist_id: &str) -> Result<Vec<Item>> {
        Ok(self
            .page(&format!("Playlists/{playlist_id}/Items"), &ItemsQuery::default())?
            .items)
    }

    pub fn create_playlist(&self, name: &str, item_ids: &[String]) -> Result<String> {
        let mut body = json!({ "Name": name, "Ids": item_ids, "UserId": self.user_id()? });
        if item_ids.is_empty() {
            // The server would take it for a list of songs.
            body["MediaType"] = "Video".into();
        }
        let created: NamedItem = self.post("Playlists", &[], Some(&body))?;
        Ok(created.id)
    }

    pub fn add_to_playlist(&self, playlist_id: &str, item_ids: &[String]) -> Result<()> {
        let query = [("ids", item_ids.join(",")), ("userId", self.user_id()?)];
        let query = query.each_ref().map(|(key, value)| (*key, value.as_str()));
        self.call(Method::POST, &format!("Playlists/{playlist_id}/Items"), &query, None)
            .map(drop)
    }

    pub fn move_playlist_entry(&self, playlist: &str, entry: &str, index: usize) -> Result<()> {
        self.call(
            Method::POST,
            &format!("Playlists/{playlist}/Items/{entry}/Move/{index}"),
            &[],
            None,
        )
        .map(drop)
    }

    pub fn remove_from_playlist(&self, playlist_id: &str, entry_ids: &[String]) -> Result<()> {
        let path = format!("Playlists/{playlist_id}/Items");
        self.call(Method::DELETE, &path, &[("entryIds", &entry_ids.join(","))], None)
            .map(drop)
    }

    pub fn create_collection(&self, name: &str, item_ids: &[String]) -> Result<()> {
        self.forget_collections();
        self.call(
            Method::POST,
            "Collections",
            &[("name", name), ("ids", &item_ids.join(","))],
            None,
        )
        .map(drop)
    }

    pub fn change_collection(&self, id: &str, item_ids: &[String], add: bool) -> Result<()> {
        self.forget_collections();
        self.call(
            if add { Method::POST } else { Method::DELETE },
            &format!("Collections/{id}/Items"),
            &[("ids", &item_ids.join(","))],
            None,
        )
        .map(drop)
    }

    pub fn delete_items(&self, ids: &[String]) -> Result<()> {
        self.call(Method::DELETE, "Items", &[("ids", &ids.join(","))], None)
            .map(drop)
    }

    pub fn refresh_item(
        &self,
        id: &str,
        mode: &str,
        replace_metadata: bool,
        replace_images: bool,
        trickplay: bool,
    ) -> Result<()> {
        self.call(
            Method::POST,
            &format!("Items/{id}/Refresh"),
            &[
                ("metadataRefreshMode", mode),
                ("imageRefreshMode", mode),
                ("replaceAllMetadata", &replace_metadata.to_string()),
                ("replaceAllImages", &replace_images.to_string()),
                ("regenerateTrickplay", &trickplay.to_string()),
            ],
            None,
        )
        .map(drop)
    }

    pub fn external_ids(&self, id: &str) -> Result<Vec<ExternalId>> {
        self.get(&format!("Items/{id}/ExternalIdInfos"), &[])
    }

    pub fn identify(&self, id: &str, kind: &str, search: Value) -> Result<Vec<Value>> {
        self.post(
            &format!("Items/RemoteSearch/{kind}"),
            &[],
            Some(&json!({"SearchInfo": search, "ItemId": id})),
        )
    }

    pub fn apply_identity(&self, id: &str, result: &Value, replace_images: bool) -> Result<()> {
        self.call(
            Method::POST,
            &format!("Items/RemoteSearch/Apply/{id}"),
            &[("replaceAllImages", &replace_images.to_string())],
            Some(result),
        )
        .map(drop)
    }

    pub fn special_features(&self, id: &str) -> Result<Vec<Item>> {
        self.get(&format!("Items/{id}/SpecialFeatures"), &[("userId", &self.user_id()?)])
    }

    pub fn local_trailers(&self, id: &str) -> Result<Vec<Item>> {
        self.get(&format!("Items/{id}/LocalTrailers"), &[("userId", &self.user_id()?)])
    }

    pub fn intros(&self, id: &str) -> Result<Vec<Item>> {
        Ok(self
            .get::<ItemsPage>(&format!("Items/{id}/Intros"), &[("userId", &self.user_id()?)])?
            .items)
    }

    pub fn theme_songs(&self, id: &str) -> Result<Vec<Item>> {
        self.theme_media(id, "ThemeSongs")
    }

    pub fn theme_videos(&self, id: &str) -> Result<Vec<Item>> {
        self.theme_media(id, "ThemeVideos")
    }

    fn theme_media(&self, id: &str, kind: &str) -> Result<Vec<Item>> {
        let query = [("userId", self.user_id()?), ("inheritFromParent", "true".to_owned())];
        let query = query.each_ref().map(|(key, value)| (*key, value.as_str()));
        Ok(self.get::<ItemsPage>(&format!("Items/{id}/{kind}"), &query)?.items)
    }

    pub fn search_hints(&self, term: &str, types: &[&str], limit: usize) -> Result<Vec<SearchHint>> {
        let (user, limit, types) = (self.user_id()?, limit.to_string(), types.join(","));
        let mut query = vec![("userId", user.as_str()), ("searchTerm", term), ("limit", &limit)];
        if !types.is_empty() {
            query.push(("includeItemTypes", &types));
        }
        Ok(self.get::<SearchHints>("Search/Hints", &query)?.search_hints)
    }

    fn toggle(&self, path: &str, on: bool, query: &[(&str, &str)]) -> Result<UserData> {
        let user = self.user_id()?;
        let mut query = query.to_vec();
        query.push(("userId", &user));
        let method = if on { Method::POST } else { Method::DELETE };
        serde_json::from_str(&self.call(method, path, &query, None)?).map_err(|e| Error::Unreadable(e.to_string()))
    }

    pub fn set_favorite(&self, id: &str, favorite: bool) -> Result<UserData> {
        self.toggle(&format!("UserFavoriteItems/{id}"), favorite, &[])
    }

    pub fn set_played(&self, id: &str, played: bool) -> Result<UserData> {
        self.toggle(&format!("UserPlayedItems/{id}"), played, &[])
    }

    pub fn set_rating(&self, id: &str, likes: Option<bool>) -> Result<UserData> {
        let value = likes.unwrap_or_default().to_string();
        let query = likes.map(|_| ("likes", value.as_str()));
        self.toggle(&format!("UserItems/{id}/Rating"), likes.is_some(), query.as_slice())
    }

    pub fn image_url(&self, item_id: &str, kind: ImageKind, options: &ImageOptions) -> Result<String> {
        let index = options.index.map(|index| format!("/{index}")).unwrap_or_default();
        let mut url = self.resolve(&format!("Items/{item_id}/Images/{kind:?}{index}"))?;
        for (key, value) in [
            ("maxWidth", options.max_width),
            ("maxHeight", options.max_height),
            ("fillWidth", options.fill_width),
            ("fillHeight", options.fill_height),
            ("quality", options.quality),
        ] {
            if let Some(value) = value {
                url.query_pairs_mut().append_pair(key, &value.to_string());
            }
        }
        for (key, value) in [("tag", &options.tag), ("format", &options.format)] {
            if let Some(value) = value {
                url.query_pairs_mut().append_pair(key, value);
            }
        }
        Ok(url.into())
    }

    pub fn change_password(&self, current: &str, new: &str) -> Result<()> {
        if new.is_empty() {
            return Err(Error::Refused(t!("Enter a new password").into()));
        }
        self.call(
            Method::POST,
            "Users/Password",
            &[("userId", &self.user_id()?)],
            Some(&json!({"CurrentPw":current,"NewPw":new,"ResetPassword":false})),
        )
        .map(drop)
    }

    pub fn set_avatar(&self, bytes: &[u8]) -> Result<()> {
        let mut url = self.resolve("UserImage")?;
        url.query_pairs_mut().append_pair("userId", &self.user_id()?);
        self.upload_image(url, bytes)
    }

    pub fn set_item_image(&self, id: &str, kind: &str, bytes: &[u8]) -> Result<()> {
        self.upload_image(self.resolve(&format!("Items/{id}/Images/{kind}"))?, bytes)
    }

    fn upload_image(&self, url: Url, bytes: &[u8]) -> Result<()> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if bytes.starts_with(b"\xff\xd8\xff") {
            "image/jpeg"
        } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            "image/webp"
        } else {
            return Err(Error::Refused(t!("Choose a PNG, JPEG or WebP image").into()));
        };
        let body = STANDARD.encode(bytes);
        let (_, mut response) = self.follow(&Method::POST, url, Some((mime, body.as_bytes())), false, None)?;
        check(&mut response)
    }

    pub fn user_image_url(&self, user: &User) -> Option<String> {
        let mut url = self.resolve("UserImage").ok()?;
        url.query_pairs_mut()
            .append_pair("userId", &user.id)
            .append_pair("tag", user.primary_image_tag.as_deref()?);
        Some(url.into())
    }

    pub fn trickplay_tile(
        &self,
        item_id: &str,
        media_source_id: &str,
        info: &TrickplayInfo,
        seconds: f64,
    ) -> Option<TrickplayTile> {
        let per_tile = info.tile_width.checked_mul(info.tile_height).filter(|n| *n > 0)?;
        if info.interval == 0 || info.thumbnail_count == 0 {
            return None;
        }
        let thumbnail = ((seconds.max(0.0) * 1000.0) as u32 / info.interval).min(info.thumbnail_count - 1);
        let (sheet, cell) = (thumbnail / per_tile, thumbnail % per_tile);
        let mut url = self
            .resolve(&format!("Videos/{item_id}/Trickplay/{}/{sheet}.jpg", info.width))
            .ok()?;
        url.query_pairs_mut().append_pair("mediaSourceId", media_source_id);
        Some(TrickplayTile {
            url: url.into(),
            x: cell % info.tile_width * info.width,
            y: cell / info.tile_width * info.height,
            width: info.width,
            height: info.height,
        })
    }

    pub fn segments(&self, item_id: &str) -> Result<Vec<MediaSegment>> {
        #[derive(Default, serde::Deserialize)]
        #[serde(default, rename_all = "PascalCase")]
        struct Page {
            #[serde(deserialize_with = "lenient")]
            items: Vec<MediaSegment>,
        }
        match self.get::<Page>(&format!("MediaSegments/{item_id}"), &[]) {
            Err(Error::NotFound) => Ok(Vec::new()),
            other => other.map(|page| page.items),
        }
    }

    pub fn playback_info(&self, item_id: &str, request: &PlaybackRequest) -> Result<PlaybackInfo> {
        let user = self.user_id()?;
        let body = json!({
            "UserId": user,
            "MediaSourceId": request.media_source_id,
            "StartTimeTicks": request.start_ticks,
            "AudioStreamIndex": request.audio_stream_index,
            "SubtitleStreamIndex": request.subtitle_stream_index,
            "MaxStreamingBitrate": request.max_bitrate.unwrap_or(1_000_000_000),
            "EnableDirectPlay": !request.force_transcode,
            "EnableDirectStream": !request.force_transcode,
            "EnableTranscoding": true,
            "AllowVideoStreamCopy": !request.force_transcode,
            "AllowAudioStreamCopy": !request.force_transcode,
            "AutoOpenLiveStream": true,
            "DeviceProfile": device_profile(request.max_bitrate, request.is_converted, &request.transcode),
        });
        self.post(
            &format!("Items/{item_id}/PlaybackInfo"),
            &[("userId", &user)],
            Some(&body),
        )
    }

    pub fn stream_url(&self, item: &Item, source: &MediaSource, play_session_id: &str) -> Result<ResolvedStream> {
        if !source.supports_direct_play
            && let Some(path) = source.transcoding_url.as_deref().filter(|path| !path.is_empty())
        {
            let mut url = self.resolve(path)?;
            let kept: Vec<_> = url
                .query_pairs()
                .into_owned()
                .filter(|(key, _)| !matches!(key.to_ascii_lowercase().as_str(), "api_key" | "apikey"))
                .collect();
            url.query_pairs_mut().clear().extend_pairs(kept);
            let method = if source.supports_direct_stream {
                PlayMethod::DirectStream
            } else {
                PlayMethod::Transcode
            };
            return Ok(ResolvedStream {
                url: url.into(),
                method,
            });
        }
        if !source.supports_direct_play && !source.supports_direct_stream {
            return Err(Error::Refused(
                t!("the server has no playable version of this item for your account").to_owned(),
            ));
        }
        let folder = if item.media_type == "Audio" { "Audio" } else { "Videos" };
        let mut url: Url = self.resolve(&format!("{folder}/{}/stream", item.id))?;
        url.query_pairs_mut()
            .append_pair("static", "true")
            .append_pair("mediaSourceId", &source.id)
            .append_pair("deviceId", self.device_id())
            .append_pair("playSessionId", play_session_id);
        for (key, value) in [("tag", &source.etag), ("liveStreamId", &source.live_stream_id)] {
            if let Some(value) = value {
                url.query_pairs_mut().append_pair(key, value);
            }
        }
        let method = if source.supports_direct_play {
            PlayMethod::DirectPlay
        } else {
            PlayMethod::DirectStream
        };
        Ok(ResolvedStream {
            url: url.into(),
            method,
        })
    }

    pub fn external_subtitles(&self, item_id: &str, source: &MediaSource) -> Vec<ExternalSubtitle> {
        source
            .media_streams
            .iter()
            .filter(|s| s.kind == "Subtitle")
            .filter(|s| match s.delivery_method.as_deref() {
                Some("External") => true,
                Some("Encode") => false,
                _ => s.is_external,
            })
            .filter_map(|s| {
                let format = match s.codec.as_str() {
                    "subrip" | "" => "srt",
                    codec => codec,
                };
                let fallback = format!("Videos/{item_id}/{}/Subtitles/{}/0/Stream.{format}", source.id, s.index);
                let path = s
                    .delivery_url
                    .as_deref()
                    .filter(|_| !s.is_external_url)
                    .unwrap_or(&fallback);
                let mut url = self.resolve(path).ok()?;
                url.set_query(None);
                // FFmpeg finds no line in a WebVTT file that Jellyfin has written. It gets the file as it is, or as SRT.
                let url = match url.as_str().strip_suffix(".webvtt") {
                    Some(start) => {
                        // It can also be a track in a file of its own that has several of them.
                        let is_file = s.path.as_ref().is_none_or(|path| path.to_lowercase().ends_with(".vtt"));
                        format!("{start}.{}", if s.is_external && is_file { "vtt" } else { "srt" })
                    }
                    None => url.into(),
                };
                Some(ExternalSubtitle {
                    index: s.index,
                    url,
                    title: s.title.clone().or_else(|| s.display_title.clone()).unwrap_or_default(),
                    language: s.language.clone().unwrap_or_default(),
                })
            })
            .collect()
    }

    pub fn report_start(&self, report: &PlaybackReport) -> Result<()> {
        self.call(Method::POST, "Sessions/Playing", &[], Some(&json!(report)))
            .map(drop)
    }

    pub fn report_progress(&self, report: &PlaybackReport) -> Result<()> {
        self.call(Method::POST, "Sessions/Playing/Progress", &[], Some(&json!(report)))
            .map(drop)
    }

    pub fn report_stopped(&self, report: &PlaybackReport) -> Result<()> {
        self.call(Method::POST, "Sessions/Playing/Stopped", &[], Some(&json!(report)))
            .map(drop)
    }

    pub fn sessions(&self) -> Result<Vec<SessionInfo>> {
        self.get("Sessions", &[("deviceId", self.device_id())])
    }

    pub fn stop_transcode(&self, play_session_id: &str) -> Result<()> {
        let query = [("deviceId", self.device_id()), ("playSessionId", play_session_id)];
        self.call(Method::DELETE, "Videos/ActiveEncodings", &query, None)
            .map(drop)
    }

    pub fn close_live_stream(&self, live_stream_id: &str) -> Result<()> {
        self.call(
            Method::POST,
            "LiveStreams/Close",
            &[("liveStreamId", live_stream_id)],
            None,
        )
        .map(drop)
    }

    pub fn post_capabilities(&self) -> Result<()> {
        let body = json!({
            "PlayableMediaTypes": ["Video", "Audio"],
            "SupportedCommands": [
                "Back", "GoHome", "GoToSettings", "GoToSearch", "ToggleFullscreen",
                "VolumeUp", "VolumeDown", "Mute", "Unmute", "ToggleMute", "SetVolume",
                "SetAudioStreamIndex", "SetSubtitleStreamIndex", "SetRepeatMode", "SetShuffleQueue",
                "DisplayContent", "DisplayMessage",
                "Play", "Playstate", "PlayNext", "PlayMediaSource"
            ],
            "SupportsMediaControl": true,
            "SupportsPersistentIdentifier": true,
            "DeviceProfile": device_profile(None, false, &BTreeSet::new()),
        });
        self.call(Method::POST, "Sessions/Capabilities/Full", &[], Some(&body))
            .map(drop)
    }

    /// The server keeps what a device has sent before, also for the next user.
    pub fn clear_capabilities(&self) -> Result<()> {
        self.call(Method::POST, "Sessions/Capabilities/Full", &[], Some(&json!({})))
            .map(drop)
    }

    fn admin_path(section: &str) -> Result<&'static str> {
        Ok(match section {
            "General" | "Display" | "Metadata" | "Resume" | "Streaming" | "Trickplay" => "System/Configuration",
            "NFO" => "System/Configuration/xbmcmetadata",
            "Transcoding" => "System/Configuration/encoding",
            "Networking" => "System/Configuration/network",
            "Recording settings" => "System/Configuration/livetv",
            "Overview" => "System/Info",
            "Sessions" => "Sessions",
            "Users" => "Users",
            "Libraries" => "Library/VirtualFolders",
            "Server Plugins" => "Plugins",
            "Server Themes" => "System/Configuration/branding",
            "Scheduled Tasks" => "ScheduledTasks",
            "Devices" => "Devices",
            "Activity" => "System/ActivityLog/Entries",
            "Logs" => "System/Logs",
            "Backups" => "Backup",
            "API Keys" => "Auth/Keys",
            "Repositories" => "Repositories",
            "Plugin Catalog" => "Packages",
            "Live TV settings" => "System/Configuration/livetv",
            _ => return Err(Error::Refused(t!("Unknown admin section").into())),
        })
    }

    pub fn admin_section(&self, section: &str) -> Result<Value> {
        let path = Self::admin_path(section)?;
        if !self.me()?.policy.is_administrator {
            return Err(Error::Unauthorized);
        }
        self.get(
            path,
            if section == "Activity" {
                &[("limit", "100")]
            } else {
                &[]
            },
        )
    }

    pub fn save_admin_settings(&self, section: &str, original: &Value, changes: &Value) -> Result<()> {
        let mut current = self.admin_section(section)?;
        let (path, values, expected) = match section {
            "Users" => {
                let id = original["Id"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
                    .ok_or(Error::NotFound)?;
                let row = current
                    .as_array_mut()
                    .and_then(|rows| rows.iter_mut().find(|u| u["Id"] == id))
                    .ok_or(Error::NotFound)?;
                (format!("Users/{id}/Policy"), &mut row["Policy"], &original["Policy"])
            }
            "Trickplay" => (
                Self::admin_path(section)?.to_string(),
                &mut current["TrickplayOptions"],
                &original["TrickplayOptions"],
            ),
            _ => {
                let path = Self::admin_path(section)?;
                if !path.starts_with("System/Configuration") {
                    return Err(Error::Refused(t!("Read-only section").into()));
                }
                (path.to_string(), &mut current, original)
            }
        };
        let edits = changes
            .as_object()
            .filter(|m| !m.is_empty())
            .ok_or_else(|| Error::Refused(t!("No changes to save").into()))?;
        for (key, value) in edits {
            let rating = matches!(key.as_str(), "MaxParentalRating" | "MaxParentalSubRating");
            let missing = rating.then_some(&Value::Null);
            let old = expected.get(key).or(missing).ok_or(Error::NotFound)?;
            if values.get(key).or(missing) != Some(old) {
                return Err(Error::Refused(
                    t!("Settings changed on the server. Refresh before saving.").into(),
                ));
            }
            if !(old.is_boolean() && value.is_boolean()
                || old.is_string() && value.is_string()
                || old.is_number() && value.is_number()
                || old.is_array() && value.is_array()
                || rating && (value.is_null() || value.is_i64()))
            {
                return Err(Error::Refused(t!("Invalid value for %{name}", name = key)));
            }
            values[key] = value.clone();
        }
        let body = if section == "Users" { &*values } else { &current };
        self.call(Method::POST, &path, &[], Some(body)).map(drop)
    }

    /// Saves the name and the rights of a user.
    pub fn save_user(&self, original: &Value, name: &str, rights: &Value) -> Result<()> {
        let has_rights = rights.as_object().is_some_and(|rights| !rights.is_empty());
        if original["Name"] != name {
            let id = original["Id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or(Error::NotFound)?;
            let mut user: Value = self.get(&format!("Users/{id}"), &[])?;
            user["Name"] = json!(name);
            self.call(Method::POST, "Users", &[("userId", id)], Some(&user))?;
            if !has_rights {
                return Ok(());
            }
        }
        self.save_admin_settings("Users", original, rights)
    }

    /// Gives another user a new password. Only an administrator can do that, and does not need the old one.
    pub fn set_password(&self, user: &str, new: &str) -> Result<()> {
        if new.is_empty() {
            return Err(Error::Refused(t!("Enter a new password").into()));
        }
        self.call(
            Method::POST,
            "Users/Password",
            &[("userId", user)],
            Some(&json!({"CurrentPw": "", "NewPw": new, "ResetPassword": false})),
        )
        .map(drop)
    }

    pub fn update_branding(&self, original: &Value, css: &str, disclaimer: &str) -> Result<()> {
        let mut current = self.admin_section("Server Themes")?;
        if &current != original || !current.is_object() {
            return Err(Error::Refused(
                t!("Server branding changed. Refresh before saving.").into(),
            ));
        }
        current["CustomCss"] = json!(css);
        current["LoginDisclaimer"] = json!(disclaimer);
        self.call(Method::POST, "System/Configuration/branding", &[], Some(&current))
            .map(drop)
    }

    pub fn save_repositories(&self, original: &Value, repositories: &[Value]) -> Result<()> {
        let current = self.admin_section("Repositories")?;
        if !current.is_array() || &current != original {
            return Err(Error::Refused(
                t!("Repositories changed. Refresh before saving.").into(),
            ));
        }
        self.call(Method::POST, "Repositories", &[], Some(&json!(repositories)))
            .map(drop)
    }

    pub fn create_backup(&self, options: &Value) -> Result<()> {
        if !self.me()?.policy.is_administrator {
            return Err(Error::Unauthorized);
        }
        self.call(Method::POST, "Backup/Create", &[], Some(options)).map(drop)
    }

    pub fn admin_action(&self, action: &str, id: &str, version: &str) -> Result<()> {
        let valid = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        let (method, path) = match action {
            "Create key" if !id.trim().is_empty() => {
                if !self.me()?.policy.is_administrator {
                    return Err(Error::Unauthorized);
                }
                return self
                    .call(Method::POST, "Auth/Keys", &[("app", id.trim())], None)
                    .map(drop);
            }
            "Delete user" if valid(id) && id != self.user_id()? => (Method::DELETE, format!("Users/{id}")),
            "Uninstall" if valid(id) && version.split('.').all(|s| s.parse::<u32>().is_ok()) => {
                (Method::DELETE, format!("Plugins/{id}/{version}"))
            }
            "Remove library" | "Forget device" if !id.is_empty() => {
                if !self.me()?.policy.is_administrator {
                    return Err(Error::Unauthorized);
                }
                let (path, key) = if action == "Remove library" {
                    ("Library/VirtualFolders", "name")
                } else {
                    ("Devices", "id")
                };
                return self.call(Method::DELETE, path, &[(key, id)], None).map(drop);
            }
            "Restart server" => (Method::POST, "System/Restart".into()),
            "Shut down server" => (Method::POST, "System/Shutdown".into()),
            "Revoke" if valid(id) => (Method::DELETE, format!("Auth/Keys/{id}")),
            "Install"
                if valid(id)
                    && !version.is_empty()
                    && !version.contains(['/', '\\', '?', '#', '%'])
                    && !matches!(version, "." | "..") =>
            {
                if !self.me()?.policy.is_administrator {
                    return Err(Error::Unauthorized);
                }
                return self
                    .call(
                        Method::POST,
                        &format!("Packages/Installed/{version}"),
                        &[("assemblyGuid", id)],
                        None,
                    )
                    .map(drop);
            }
            "Refresh guide" => {
                let tasks = self.admin_section("Scheduled Tasks")?;
                let task = tasks
                    .as_array()
                    .and_then(|rows| rows.iter().find(|t| t["Key"] == "RefreshGuide"))
                    .and_then(|t| t["Id"].as_str())
                    .ok_or(Error::NotFound)?;
                return self.admin_action("Run", task, "");
            }
            "Scan libraries" => (Method::POST, "Library/Refresh".to_owned()),
            "Run" | "Stop" if valid(id) => (
                if action == "Run" { Method::POST } else { Method::DELETE },
                format!("ScheduledTasks/Running/{id}"),
            ),
            "Enable" | "Disable" if valid(id) && version.split('.').all(|s| s.parse::<u32>().is_ok()) => {
                (Method::POST, format!("Plugins/{id}/{version}/{action}"))
            }
            "Pause" | "Unpause" | "Stop playback" if valid(id) => {
                let command = if action == "Stop playback" { "Stop" } else { action };
                (Method::POST, format!("Sessions/{id}/Playing/{command}"))
            }
            _ => return Err(Error::Refused(t!("Invalid server action").into())),
        };
        if !self.me()?.policy.is_administrator {
            return Err(Error::Unauthorized);
        }
        self.call(method, &path, &[], None).map(drop)
    }

    pub fn recordings(&self, start: usize) -> Result<ItemsPage> {
        self.page(
            "LiveTv/Recordings",
            &ItemsQuery {
                start,
                limit: Some(60),
                ..Default::default()
            },
        )
    }

    pub fn active_recordings(&self, limit: usize) -> Result<Vec<Item>> {
        let query = ItemsQuery {
            limit: Some(limit),
            extra: vec![("isInProgress".into(), "true".into())],
            ..Default::default()
        };
        Ok(self.page("LiveTv/Recordings", &query)?.items)
    }

    /// Plans a recording. What is planned already stays as it is, because the server would record a series twice.
    pub fn record_program(&self, id: &str, series: bool) -> Result<()> {
        let planned = if series { "SeriesTimerId" } else { "TimerId" };
        let program = self.item(id)?;
        if program.raw[planned].as_str().is_some_and(|timer| !timer.is_empty()) {
            return Ok(());
        }
        let defaults: Value = self.get("LiveTv/Timers/Defaults", &[("programId", id)])?;
        if !defaults.is_object() {
            return Err(Error::Refused(t!("Recording defaults unavailable").into()));
        }
        self.call(
            Method::POST,
            if series { "LiveTv/SeriesTimers" } else { "LiveTv/Timers" },
            &[],
            Some(&defaults),
        )
        .map(drop)
    }

    pub fn recording_schedule(&self, series: bool) -> Result<Vec<Item>> {
        let page: ItemsPage = self.get(if series { "LiveTv/SeriesTimers" } else { "LiveTv/Timers" }, &[])?;
        let mut items = page.items;
        if !series {
            items.sort_by(|a, b| a.start_date.cmp(&b.start_date));
        }
        Ok(items)
    }

    pub fn cancel_recording(&self, id: &str, series: bool) -> Result<()> {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(Error::Refused(t!("Invalid recording ID").into()));
        }
        let path = if series { "SeriesTimers" } else { "Timers" };
        self.call(Method::DELETE, &format!("LiveTv/{path}/{id}"), &[], None)
            .map(drop)
    }

    pub fn live_channels(&self, query: &ItemsQuery) -> Result<ItemsPage> {
        self.page("LiveTv/Channels", query)
    }

    /// `category` is the name of a filter like `isMovie`, or empty.
    pub fn live_programs(&self, channel_ids: &[String], from: &str, until: &str, category: &str) -> Result<Vec<Item>> {
        let mut query = ItemsQuery {
            sort_by: vec!["StartDate".to_owned()],
            ..Default::default()
        };
        for (key, value) in [
            ("channelIds", channel_ids.join(",")),
            ("minEndDate", from.to_owned()),
            ("maxStartDate", until.to_owned()),
        ] {
            if !value.is_empty() {
                query.extra.push((key.to_owned(), value));
            }
        }
        if !category.is_empty() {
            query.extra.push((category.to_owned(), "true".to_owned()));
        }
        Ok(self.page("LiveTv/Programs", &query)?.items)
    }

    pub fn album_tracks(&self, id: &str) -> Result<Vec<Item>> {
        Ok(self
            .items(&ItemsQuery {
                parent_id: Some(id.to_owned()),
                types: vec!["Audio".into()],
                recursive: true,
                sort_by: vec!["ParentIndexNumber".into(), "IndexNumber".into(), "SortName".into()],
                ..Default::default()
            })?
            .items)
    }

    pub fn albums(&self, artist_id: Option<&str>, query: &ItemsQuery) -> Result<ItemsPage> {
        self.items(&ItemsQuery {
            types: vec!["MusicAlbum".to_owned()],
            album_artist_ids: artist_id.map(str::to_owned).into_iter().collect(),
            recursive: true,
            ..query.clone()
        })
    }

    pub fn artists(&self, query: &ItemsQuery) -> Result<ItemsPage> {
        self.page("Artists/AlbumArtists", query)
    }

    pub fn instant_mix(&self, id: &str, limit: usize) -> Result<Vec<Item>> {
        let query = ItemsQuery {
            limit: Some(limit),
            ..Default::default()
        };
        Ok(self.page(&format!("Items/{id}/InstantMix"), &query)?.items)
    }

    pub fn lyrics(&self, id: &str) -> Result<Lyrics> {
        match self.get(&format!("Audio/{id}/Lyrics"), &[]) {
            Err(Error::NotFound) => Ok(Lyrics::default()),
            other => other,
        }
    }

    pub fn save_lyrics(&self, id: &str, file_name: &str, bytes: &[u8]) -> Result<Lyrics> {
        let mut url = self.resolve(&format!("Audio/{id}/Lyrics"))?;
        url.query_pairs_mut().append_pair("fileName", file_name);
        let (_, mut response) = self.follow(&Method::POST, url, Some(("text/plain", bytes)), false, None)?;
        check(&mut response)?;
        serde_json::from_str(&read_text(&mut response)?).map_err(|e| Error::Unreadable(e.to_string()))
    }

    pub fn parental_ratings(&self) -> Result<Vec<ParentalRating>> {
        self.get("Localization/ParentalRatings", &[])
    }

    pub fn display_preferences(&self, id: &str, client: &str) -> Result<DisplayPreferences> {
        self.get(
            &format!("DisplayPreferences/{id}"),
            &[("userId", &self.user_id()?), ("client", client)],
        )
    }

    pub fn edit_display_preferences(
        &self,
        id: &str,
        client: &str,
        edit: impl FnOnce(&mut serde_json::Map<String, Value>),
    ) -> Result<()> {
        let _editing = self.inner.editing.lock();
        let path = format!("DisplayPreferences/{id}");
        let query = [("userId", self.user_id()?), ("client", client.to_owned())];
        let query = query.each_ref().map(|(key, value)| (*key, value.as_str()));
        let mut preferences: Value = self.get(&path, &query)?;
        let custom = preferences.get_mut("CustomPrefs").and_then(Value::as_object_mut);
        edit(custom.ok_or_else(|| Error::Unreadable(t!("Missing display preferences").into()))?);
        self.call(Method::POST, &path, &query, Some(&preferences)).map(drop)
    }

    pub fn save_display_preferences(&self, id: &str, client: &str, preferences: &DisplayPreferences) -> Result<()> {
        let query = [("userId", self.user_id()?), ("client", client.to_owned())];
        let query = query.each_ref().map(|(key, value)| (*key, value.as_str()));
        self.call(
            Method::POST,
            &format!("DisplayPreferences/{id}"),
            &query,
            Some(&json!(preferences)),
        )
        .map(drop)
    }
}
