use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

pub const TICKS_PER_SECOND: f64 = 10_000_000.0;

pub(crate) fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

macro_rules! model {
    ($($name:ident { $($(#[$meta:meta])* $field:ident: $ty:ty,)* })*) => {$(
        #[derive(Clone, Debug, Default, Serialize, Deserialize)]
        #[serde(default, rename_all = "PascalCase")]
        pub struct $name {
            $($(#[$meta])* #[serde(deserialize_with = "lenient")] pub $field: $ty,)*
        }
    )*};
}

model! {
    ExternalId {
        name: String,
        key: String,
        #[serde(rename = "Type")]
        kind: Option<String>,
    }
    PublicInfo {
        id: String,
        server_name: String,
        version: String,
        product_name: String,
        local_address: String,
        startup_wizard_completed: Option<bool>,
    }
    FoundServer {
        address: String,
        id: String,
        name: String,
    }
    ForgotPassword {
        action: String,
        pin_file: String,
    }
    User {
        id: String,
        name: String,
        server_id: String,
        primary_image_tag: Option<String>,
        has_password: bool,
        last_login_date: Option<String>,
        policy: UserPolicy,
        configuration: UserConfiguration,
    }
    UserPolicy {
        is_administrator: bool,
        enable_content_deletion: bool,
        enable_collection_management: bool,
        enable_subtitle_management: bool,
        enable_lyric_management: bool,
        enable_content_downloading: bool,
        enable_live_tv_access: bool,
        enable_live_tv_management: bool,
        sync_play_access: String,
        enable_media_playback: bool,
        enable_video_playback_transcoding: bool,
    }
    UserConfiguration {
        audio_language_preference: Option<String>,
        subtitle_language_preference: Option<String>,
        subtitle_mode: String,
        play_default_audio_track: bool,
        remember_audio_selections: bool,
        remember_subtitle_selections: bool,
        enable_next_episode_auto_play: bool,
        hide_played_in_latest: bool,
        latest_items_excludes: Vec<String>,
        my_media_excludes: Vec<String>,
        ordered_views: Vec<String>,
    }
    QuickConnect {
        authenticated: bool,
        secret: String,
        code: String,
    }
    NamedItem {
        id: String,
        name: String,
    }
    Person {
        id: String,
        name: String,
        role: Option<String>,
        #[serde(rename = "Type")]
        kind: String,
        primary_image_tag: Option<String>,
    }
    UserData {
        item_id: String,
        key: String,
        played: bool,
        is_favorite: bool,
        likes: Option<bool>,
        rating: Option<f64>,
        play_count: i64,
        playback_position_ticks: i64,
        played_percentage: Option<f64>,
        unplayed_item_count: Option<i64>,
        last_played_date: Option<String>,
    }
    Chapter {
        name: String,
        start_position_ticks: i64,
        image_tag: Option<String>,
    }
    ExternalUrl {
        name: String,
        url: String,
    }
    TrickplayInfo {
        width: u32,
        height: u32,
        tile_width: u32,
        tile_height: u32,
        thumbnail_count: u32,
        interval: u32,
        bandwidth: u64,
    }
    MediaStream {
        index: i32,
        #[serde(rename = "Type")]
        kind: String,
        codec: String,
        profile: Option<String>,
        language: Option<String>,
        title: Option<String>,
        display_title: Option<String>,
        is_default: bool,
        is_forced: bool,
        is_external: bool,
        is_external_url: bool,
        path: Option<String>,
        is_hearing_impaired: bool,
        is_text_subtitle_stream: bool,
        is_interlaced: bool,
        supports_external_stream: bool,
        delivery_method: Option<String>,
        delivery_url: Option<String>,
        width: Option<i32>,
        height: Option<i32>,
        real_frame_rate: Option<f64>,
        average_frame_rate: Option<f64>,
        bit_rate: Option<i64>,
        bit_depth: Option<i32>,
        channels: Option<i32>,
        channel_layout: Option<String>,
        sample_rate: Option<i32>,
        video_range: Option<String>,
        video_range_type: Option<String>,
    }
    MediaSource {
        id: String,
        name: String,
        container: String,
        path: Option<String>,
        size: Option<i64>,
        bitrate: Option<i64>,
        run_time_ticks: Option<i64>,
        #[serde(rename = "ETag")]
        etag: Option<String>,
        is_remote: bool,
        is_infinite_stream: bool,
        supports_direct_play: bool,
        supports_direct_stream: bool,
        supports_transcoding: bool,
        transcoding_url: Option<String>,
        transcoding_container: Option<String>,
        live_stream_id: Option<String>,
        default_audio_stream_index: Option<i32>,
        default_subtitle_stream_index: Option<i32>,
        media_streams: Vec<MediaStream>,
    }
    PlaybackInfo {
        media_sources: Vec<MediaSource>,
        play_session_id: String,
        error_code: Option<String>,
    }
    SessionInfo {
        play_state: PlayState,
        transcoding_info: Option<TranscodingInfo>,
    }
    PlayState {
        media_source_id: Option<String>,
    }
    TranscodingInfo {
        audio_codec: String,
        video_codec: String,
        container: String,
        is_video_direct: bool,
        is_audio_direct: bool,
        hardware_acceleration_type: Option<String>,
        transcode_reasons: Vec<String>,
    }
    MediaSegment {
        id: String,
        item_id: String,
        #[serde(rename = "Type")]
        kind: String,
        start_ticks: i64,
        end_ticks: i64,
    }
    SearchHint {
        id: String,
        name: String,
        #[serde(rename = "Type")]
        kind: String,
        media_type: String,
        production_year: Option<i32>,
        run_time_ticks: Option<i64>,
        series: Option<String>,
        album: Option<String>,
        album_id: Option<String>,
        album_artist: Option<String>,
        artists: Vec<String>,
        index_number: Option<i32>,
        parent_index_number: Option<i32>,
        primary_image_tag: Option<String>,
        thumb_image_tag: Option<String>,
        thumb_image_item_id: Option<String>,
        backdrop_image_tag: Option<String>,
        backdrop_image_item_id: Option<String>,
    }
    SearchHints {
        search_hints: Vec<SearchHint>,
        total_record_count: i64,
    }
    LyricLine {
        text: String,
        start: Option<i64>,
    }
    Lyrics {
        lyrics: Vec<LyricLine>,
    }
    DisplayPreferences {
        id: String,
        view_type: Option<String>,
        sort_by: Option<String>,
        sort_order: Option<String>,
        index_by: Option<String>,
        remember_indexing: bool,
        remember_sorting: bool,
        primary_image_height: i32,
        primary_image_width: i32,
        scroll_direction: Option<String>,
        show_backdrop: bool,
        show_sidebar: bool,
        client: Option<String>,
        custom_prefs: BTreeMap<String, Option<String>>,
    }
    ParentalRating {
        name: String,
        value: Option<i64>,
    }
    ItemsPage {
        items: Vec<Item>,
        total_record_count: i64,
        start_index: i64,
    }
    ItemData {
        id: String,
        name: String,
        #[serde(rename = "Type")]
        kind: String,
        media_type: String,
        collection_type: Option<String>,
        is_folder: bool,
        location_type: Option<String>,
        original_title: Option<String>,
        sort_name: Option<String>,
        overview: Option<String>,
        taglines: Vec<String>,
        genres: Vec<String>,
        genre_items: Vec<NamedItem>,
        tags: Vec<String>,
        studios: Vec<NamedItem>,
        people: Vec<Person>,
        production_year: Option<i32>,
        premiere_date: Option<String>,
        start_date: Option<String>,
        end_date: Option<String>,
        date_created: Option<String>,
        status: Option<String>,
        community_rating: Option<f64>,
        critic_rating: Option<f64>,
        official_rating: Option<String>,
        run_time_ticks: Option<i64>,
        index_number: Option<i32>,
        index_number_end: Option<i32>,
        parent_index_number: Option<i32>,
        parent_id: Option<String>,
        series_id: Option<String>,
        series_name: Option<String>,
        season_id: Option<String>,
        season_name: Option<String>,
        album: Option<String>,
        album_id: Option<String>,
        album_artist: Option<String>,
        album_artists: Vec<NamedItem>,
        artists: Vec<String>,
        artist_items: Vec<NamedItem>,
        has_lyrics: bool,
        image_tags: BTreeMap<String, String>,
        backdrop_image_tags: Vec<String>,
        image_blur_hashes: BTreeMap<String, BTreeMap<String, String>>,
        primary_image_aspect_ratio: Option<f64>,
        parent_backdrop_item_id: Option<String>,
        parent_backdrop_image_tags: Vec<String>,
        parent_logo_item_id: Option<String>,
        parent_logo_image_tag: Option<String>,
        parent_thumb_item_id: Option<String>,
        parent_thumb_image_tag: Option<String>,
        series_primary_image_tag: Option<String>,
        album_primary_image_tag: Option<String>,
        user_data: UserData,
        media_sources: Vec<MediaSource>,
        media_streams: Vec<MediaStream>,
        width: Option<i32>,
        height: Option<i32>,
        chapters: Vec<Chapter>,
        trickplay: BTreeMap<String, BTreeMap<String, TrickplayInfo>>,
        provider_ids: BTreeMap<String, String>,
        external_urls: Vec<ExternalUrl>,
        remote_trailers: Vec<ExternalUrl>,
        local_trailer_count: i64,
        special_feature_count: i64,
        child_count: Option<i64>,
        recursive_item_count: Option<i64>,
        playlist_item_id: Option<String>,
        can_delete: bool,
        can_download: bool,
        channel_id: Option<String>,
        channel_name: Option<String>,
        channel_number: Option<String>,
        current_program: Option<Box<Item>>,
    }
}

#[derive(Clone, Debug, Default)]
pub struct Item {
    pub raw: Arc<Value>,
    pub data: ItemData,
}

impl Deref for Item {
    type Target = ItemData;

    fn deref(&self) -> &ItemData {
        &self.data
    }
}

impl DerefMut for Item {
    fn deref_mut(&mut self) -> &mut ItemData {
        &mut self.data
    }
}

impl<'de> Deserialize<'de> for Item {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(d)?;
        let data = ItemData::deserialize(&raw).map_err(serde::de::Error::custom)?;
        Ok(Self {
            raw: Arc::new(raw),
            data,
        })
    }
}

impl Serialize for Item {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.raw.serialize(s)
    }
}

impl MediaSource {
    pub fn is_direct(&self) -> bool {
        self.supports_direct_play || self.transcoding_url.is_none()
    }

    pub fn video(&self) -> Option<&MediaStream> {
        self.media_streams.iter().find(|s| s.kind == "Video")
    }
}

impl Item {
    pub fn duration(&self) -> Option<f64> {
        self.run_time_ticks.map(|t| t as f64 / TICKS_PER_SECOND)
    }

    pub fn resume_position(&self) -> f64 {
        self.user_data.playback_position_ticks as f64 / TICKS_PER_SECOND
    }

    pub fn video(&self) -> Option<&MediaStream> {
        self.media_streams.iter().find(|s| s.kind == "Video")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayMethod {
    #[default]
    DirectPlay,
    DirectStream,
    Transcode,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PlaybackReport {
    pub item_id: String,
    pub media_source_id: String,
    pub play_session_id: String,
    pub live_stream_id: Option<String>,
    pub playlist_item_id: Option<String>,
    pub position_ticks: i64,
    pub is_paused: bool,
    pub is_muted: bool,
    pub volume_level: i32,
    pub play_method: PlayMethod,
    pub audio_stream_index: Option<i32>,
    pub subtitle_stream_index: Option<i32>,
    pub can_seek: bool,
    pub repeat_mode: String,
    pub failed: bool,
}
