use std::io::Read;

use jiff::Timestamp;
use jiff::fmt::rfc2822;
use serde_json::Value;

use super::line::Download;
use super::*;

/// A file from the server, or the rest of it.
pub(crate) struct Part {
    pub start: u64,
    pub total: Option<u64>,
    /// `Last-Modified`, which tells whether the rest belongs to the same file.
    pub changed: Option<String>,
    /// It is the part that was asked for. Something in front of the server answers with a page of its own instead.
    pub is_right: bool,
    pub body: Box<dyn Read + Send>,
}

/// What a conversion consists of. The server makes a piece when it is asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PieceList {
    /// The lengths of all pieces, to see whether another list has the same ones.
    pub lengths: Vec<String>,
    pub addresses: Vec<Url>,
}

/// When the server takes a position, and when it counts a title as watched.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ResumeRules {
    /// Percent.
    pub from: f64,
    pub to: f64,
    /// Seconds.
    pub shortest: f64,
    /// Minutes of an audiobook, from its start and before its end.
    pub book_from: f64,
    pub book_left: f64,
}

impl Default for ResumeRules {
    fn default() -> Self {
        Self {
            from: 5.,
            to: 90.,
            shortest: 300.,
            book_from: 5.,
            book_left: 5.,
        }
    }
}

impl Client {
    /// Like `apart`, for files that take hours. A connection that is silent for too long ends.
    pub(crate) fn for_files(&self, silence: Duration) -> Self {
        Self {
            inner: self.inner.clone(),
            agent: agent(Some(silence)),
            is_closed: Default::default(),
            is_probe: false,
        }
    }

    /// Whether the server with this id answers, and not something in front of it. It gets little time for that, because
    /// somebody waits for what follows from it.
    pub fn is_server(&self, id: &str) -> bool {
        let quick = Self {
            agent: agent(Some(Duration::from_secs(10))),
            is_probe: true,
            ..self.clone()
        };
        quick.public_info().is_ok_and(|info| info.id == id)
    }

    /// Who is signed in, if the server with this id says so. Something else can be at its address and refuse everybody, like
    /// the router of another network.
    pub fn me_at(&self, id: &str) -> Result<User> {
        self.me().map_err(|error| match error {
            Error::Unauthorized if !self.is_server(id) => self.no_answer(),
            error => error,
        })
    }

    /// Whether an error means that the server with this id is not there. Something else can have answered in its place, like
    /// the sign-in page of a network, so most errors count only if the server does not say its id. An answer that takes too
    /// long is no sign of it either.
    pub fn has_lost(&self, error: &Error, id: &str) -> bool {
        match error {
            Error::InvalidAddress(_) | Error::Refused(_) => false,
            error if error.is_away() && !error.is_late() => true,
            _ => !self.is_server(id),
        }
    }

    /// The original file of a version, from `start` on, or from its beginning if the server has no such part.
    pub(crate) fn original(&self, source_id: &str, start: u64) -> Result<Part> {
        let url = self.resolve(&format!("Items/{source_id}/Download"))?;
        let (_, mut response) = self.follow(&Method::GET, url, None, true, Some(&format!("bytes={start}-")))?;
        let text = |name| response.headers().get(name).and_then(|value| value.to_str().ok());
        let changed = text(header::LAST_MODIFIED).map(str::to_owned);
        let range = text(header::CONTENT_RANGE).and_then(|value| value.strip_prefix("bytes "));
        let length = text(header::CONTENT_LENGTH).and_then(|value| value.parse().ok());
        let is_part = matches!(response.status().as_u16(), 206 | 416);
        let (from, total) = if is_part {
            let (part, total) = range.and_then(|range| range.split_once('/')).unwrap_or_default();
            let from = part.split_once('-').and_then(|(from, _)| from.parse().ok());
            // After the last byte there is nothing to send. The file is whole if it has not changed.
            let from = from.or_else(|| total.parse().ok().filter(|total| part == "*" && *total == start));
            (from, total.parse().ok())
        } else {
            check(&mut response)?;
            refuse_page(&response)?;
            (Some(0), length)
        };
        let is_right = is_part && from == Some(start);
        if !is_right && from != Some(0) {
            if start == 0 {
                return Err(Error::Unreadable(t!("it is another part of the file").to_owned()));
            }
            let whole = self.original(source_id, 0)?;
            return Ok(Part {
                is_right: false,
                ..whole
            });
        }
        let is_over = response.status() == 416;
        Ok(Part {
            start: from.unwrap_or_default(),
            total,
            changed,
            is_right,
            body: if is_over {
                Box::new(std::io::empty())
            } else {
                Box::new(Download(self.clone(), response.into_body().into_reader()))
            },
        })
    }

    pub(crate) fn pieces(&self, address: &str) -> Result<PieceList> {
        let lines = |url: &Url| -> Result<Vec<String>> {
            let (_, mut response) = self.follow(&Method::GET, url.clone(), None, false, None)?;
            check(&mut response)?;
            Ok(read_text(&mut response)?
                .lines()
                .map(|line| line.trim().to_owned())
                .collect())
        };
        let unreadable = |reason: &str| Error::Unreadable(reason.to_owned());
        let is_address = |line: &&String| !line.is_empty() && !line.starts_with('#');
        let main = Url::parse(address).map_err(|_| Error::InvalidAddress(address.to_owned()))?;
        let list = lines(&main)?;
        let list = list
            .iter()
            .find(is_address)
            .and_then(|line| main.join(line).ok())
            .ok_or_else(|| unreadable(t!("the list of the conversion is empty")))?;
        let found = lines(&list)?;
        // Without an end it would be a live stream, and with a map the pieces could not go into one file.
        if !found.iter().any(|line| line == "#EXT-X-ENDLIST") || found.iter().any(|line| line.starts_with("#EXT-X-MAP"))
        {
            return Err(unreadable(t!("the conversion cannot be saved")));
        }
        let lengths = found.iter().filter_map(|line| line.strip_prefix("#EXTINF:"));
        let addresses = found.iter().filter(is_address).filter_map(|line| list.join(line).ok());
        let pieces = PieceList {
            lengths: lengths.map(str::to_owned).collect(),
            addresses: addresses.collect(),
        };
        if pieces.addresses.is_empty() || pieces.addresses.len() != pieces.lengths.len() {
            return Err(unreadable(t!("the list of the conversion is broken")));
        }
        Ok(pieces)
    }

    /// The content of one address of the server, and how long it is if the server says so.
    pub(crate) fn piece(&self, url: &Url) -> Result<(Option<u64>, Box<dyn Read + Send>)> {
        let (_, mut response) = self.follow(&Method::GET, url.clone(), None, false, Some(""))?;
        check(&mut response)?;
        refuse_page(&response)?;
        let length = response.headers().get(header::CONTENT_LENGTH);
        let length = length.and_then(|value| value.to_str().ok()?.parse().ok());
        Ok((
            length,
            Box::new(Download(self.clone(), response.into_body().into_reader())),
        ))
    }

    /// The clock of the server.
    pub fn time(&self) -> Result<Timestamp> {
        let url = self.resolve("System/Info/Public")?;
        let (_, mut response) = self.follow(&Method::GET, url, None, false, None)?;
        check(&mut response)?;
        let date = response.headers().get(header::DATE).and_then(|date| date.to_str().ok());
        date.and_then(|date| rfc2822::parse(date).ok())
            .map(|date| date.timestamp())
            .ok_or_else(|| Error::Unreadable(t!("the server does not say what time it is").to_owned()))
    }

    pub fn resume_rules(&self) -> Result<ResumeRules> {
        let settings: Value = self.get("System/Configuration", &[])?;
        let number = |key: &str| settings[key].as_f64();
        let usual = ResumeRules::default();
        Ok(ResumeRules {
            from: number("MinResumePct").unwrap_or(usual.from),
            to: number("MaxResumePct").unwrap_or(usual.to),
            shortest: number("MinResumeDurationSeconds").unwrap_or(usual.shortest),
            book_from: number("MinAudiobookResume").unwrap_or(usual.book_from),
            book_left: number("MaxAudiobookResume").unwrap_or(usual.book_left),
        })
    }

    pub fn user_data(&self, id: &str) -> Result<UserData> {
        self.get(&format!("UserItems/{id}/UserData"), &[("userId", &self.user_id()?)])
    }

    /// Changes only what is in `change`, and starts no session.
    pub fn set_user_data(&self, id: &str, change: &Value) -> Result<UserData> {
        self.post(
            &format!("UserItems/{id}/UserData"),
            &[("userId", &self.user_id()?)],
            Some(change),
        )
    }
}

/// A page for a browser is never a part of a video, whatever its status says.
fn refuse_page(response: &Response<ureq::Body>) -> Result<()> {
    let kind = response.headers().get(header::CONTENT_TYPE);
    let kind = kind.and_then(|kind| kind.to_str().ok()).unwrap_or_default();
    if kind.to_ascii_lowercase().starts_with("text/html") {
        return Err(Error::Unreadable(t!("it is a web page").to_owned()));
    }
    Ok(())
}

impl UserData {
    pub fn last_played(&self) -> Option<Timestamp> {
        self.last_played_date.as_ref()?.parse().ok()
    }
}

impl Item {
    pub(crate) fn set_user_data(&mut self, data: &UserData) {
        let mut raw = Value::clone(&self.raw);
        raw["UserData"] = serde_json::json!(data);
        self.raw = Arc::new(raw);
        self.data.user_data = data.clone();
    }
}
