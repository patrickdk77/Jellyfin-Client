use serde::{Deserialize, Serialize};

use crate::api::{MediaSource, MediaStream};
use jfc_text::{number, t};

const CLASSES: [(i32, i32, &str); 9] = [
    (426, 240, "240p"),
    (640, 360, "360p"),
    (854, 480, "480p"),
    (1024, 576, "576p"),
    (1280, 720, "720p"),
    (2048, 1080, "1080p"),
    (2560, 1440, "1440p"),
    (4096, 2160, "4K"),
    (8192, 4320, "8K"),
];

/// In Mbps. How large the picture is at each speed is up to the server.
const STEPS: [u64; 7] = [60, 40, 24, 16, 8, 3, 1];

/// The most that a video may need, in Mbps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quality(u64);

impl Quality {
    pub fn all() -> impl Iterator<Item = Self> + Clone {
        STEPS.into_iter().map(Self)
    }

    pub fn max_bitrate(self, limit: Option<u64>) -> u64 {
        let bits = self.0 * 1_000_000;
        limit.map_or(bits, |limit| limit.min(bits))
    }

    pub fn label(self) -> String {
        t!("%{rate} Mbps", rate = self.0)
    }
}

/// The steps that need less than the video and the limit in the settings, and the one that is on.
pub(crate) fn steps(source: &MediaSource, limit: Option<u64>, chosen: Option<Quality>) -> Vec<Quality> {
    if source.video().is_none() {
        return Vec::new();
    }
    let most = source.bitrate.map(|bits| bits as u64).into_iter().chain(limit).min();
    let is_less = |step: &Quality| most.is_none_or(|most| step.max_bitrate(None) < most);
    Quality::all()
        .filter(|step| is_less(step) || chosen == Some(*step))
        .collect()
}

fn fits(source: &MediaSource, limit: Option<u64>) -> bool {
    limit.is_none_or(|limit| source.bitrate.is_some_and(|bits| bits as u64 <= limit))
}

pub fn original_label(source: &MediaSource, limit: Option<u64>) -> String {
    match limit.filter(|_| !source.is_direct() && !fits(source, limit)) {
        Some(limit) => t!("Up to %{rate}", rate = bitrate(limit as f64)),
        None => t!("Original", context = "quality").to_owned(),
    }
}

/// "Automatic" with what it does now. `chosen` is the speed that is on.
pub fn automatic_label(source: &MediaSource, limit: Option<u64>, chosen: Option<Quality>) -> String {
    match (chosen, limit.filter(|_| !source.is_direct() && !fits(source, limit))) {
        (Some(chosen), _) => t!("Automatic (%{quality})", quality = chosen.label()),
        (None, Some(limit)) => t!("Automatic (up to %{rate})", rate = bitrate(limit as f64)),
        (None, None) => t!("Automatic (original)").to_owned(),
    }
}

/// Equal versions get their name as well, and a number if they have the same name.
pub fn version_labels(sources: &[MediaSource]) -> Vec<String> {
    let is_unique = |labels: &[String], label| labels.iter().filter(|other| *other == label).count() == 1;
    let labels: Vec<_> = sources.iter().map(version_label).collect();
    let named = labels.iter().zip(sources).map(|(label, source)| {
        if is_unique(&labels, label) || source.name.is_empty() {
            label.clone()
        } else {
            format!("{label}, {}", source.name)
        }
    });
    let named: Vec<_> = named.collect();
    let numbered = named.iter().enumerate().map(|(n, label)| {
        if is_unique(&named, label) {
            label.clone()
        } else {
            t!("%{name}, version %{number}", name = label, number = n + 1)
        }
    });
    numbered.collect()
}

fn version_label(source: &MediaSource) -> String {
    let format = format_label(source);
    source
        .bitrate
        .map_or(format.clone(), |bits| format!("{format}, {}", bitrate(bits as f64)))
}

pub fn format_label(source: &MediaSource) -> String {
    let Some(video) = source.video() else {
        return source.name.clone();
    };
    let class = stream_class(video).map(|at| CLASSES[at].2.to_owned());
    let codec = Some(video.codec.to_uppercase()).filter(|codec| !codec.is_empty());
    let words = [class, range(video).map(str::to_owned), codec];
    words.into_iter().flatten().collect::<Vec<_>>().join(" ")
}

pub(crate) fn same_version(old: &MediaSource, new: &[MediaSource]) -> Option<usize> {
    let class = |s: &MediaSource| s.video().and_then(stream_class);
    let differences = |(_, s): &(usize, &MediaSource)| {
        (
            s.id != old.id,
            s.name != old.name,
            class(s) != class(old),
            s.video().and_then(range) != old.video().and_then(range),
        )
    };
    let fitting = new
        .iter()
        .enumerate()
        .filter(|(_, s)| s.name == old.name || class(s) == class(old));
    fitting.min_by_key(differences).map(|(at, _)| at)
}

/// The name of the HDR format, `None` for a video without HDR.
pub fn range(video: &MediaStream) -> Option<&str> {
    match video.video_range_type.as_deref()? {
        "SDR" | "Unknown" => None,
        "HDR10Plus" => Some("HDR10+"),
        kind if kind.starts_with("DOVI") => Some("Dolby Vision"),
        kind => Some(kind),
    }
}

/// How mpv calls the light curve of an HDR video, `None` for a video without HDR.
pub(crate) fn transfer(video: &MediaStream) -> Option<&'static str> {
    match video.video_range_type.as_deref()? {
        "SDR" | "DOVIWithSDR" | "Unknown" => None,
        "HLG" | "DOVIWithHLG" => Some("hlg"),
        _ => Some("pq"),
    }
}

fn stream_class(stream: &MediaStream) -> Option<usize> {
    class(stream.width?, stream.height?)
}

fn class(width: i32, height: i32) -> Option<usize> {
    let (long, short) = (width.max(height), width.min(height));
    let fits = CLASSES.iter().position(|(w, h, _)| long <= *w && short <= *h);
    (short > 0).then(|| fits.unwrap_or(CLASSES.len() - 1))
}

fn bitrate(bits: f64) -> String {
    let mbps = bits / 1e6;
    if mbps < 1.0 {
        t!("%{rate} kbps", rate = number(mbps * 1000.0, 0))
    } else if mbps < 10.0 {
        t!("%{rate} Mbps", rate = number(mbps, 1))
    } else {
        t!("%{rate} Mbps", rate = number(mbps, 0))
    }
}

#[cfg(test)]
mod tests;
