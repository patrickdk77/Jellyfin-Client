mod admin;
mod ech;
mod endpoints;
pub use admin::AdminEditor;
mod line;
mod models;
mod offline;
mod relay;
mod socket;

use std::fmt;
use std::io::Read;
use std::net::UdpSocket;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use arc_swap::ArcSwapOption;
use jfc_text::{t, texts};
use serde::de::DeserializeOwned;
use serde_json::Value;
use ureq::Agent;
use ureq::http::{Method, Request, Response, header};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::unversioned::resolver::DefaultResolver;
use url::Url;

pub use endpoints::*;
pub(crate) use line::{Line, Speed, bits};
pub(crate) use models::lenient;
pub use models::*;
pub(crate) use offline::Part;
pub use offline::ResumeRules;
pub use relay::Relay;
pub use socket::*;

pub(crate) const USER_AGENT: &str = "kasafin";
const MAX_REDIRECTS: usize = 5;
const MAX_BODY: u64 = 128 << 20;
const TOO_LATE: &str = texts!("it took too long to answer");

#[expect(deprecated)]
pub(crate) static CRYPTO: LazyLock<Arc<rustls::crypto::CryptoProvider>> =
    LazyLock::new(|| Arc::new(rustls::crypto::ring::default_provider()));

pub static COMPUTER_NAME: LazyLock<String> = LazyLock::new(|| {
    #[cfg(target_os = "android")]
    let name = std::process::Command::new("getprop")
        .arg("ro.product.model")
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default();
    #[cfg(not(target_os = "android"))]
    let name = {
        let name = gethostname::gethostname().to_string_lossy().into_owned();
        name.split('.').next().unwrap_or_default().to_owned()
    };
    if name.is_empty() || name == "localhost" {
        return "Desktop".to_owned();
    }
    name
});

pub fn find_servers(target: &str, wait: Duration) -> std::io::Result<Vec<FoundServer>> {
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.set_broadcast(true)?;
    socket.send_to(b"who is JellyfinServer?", target)?;
    let end = Instant::now() + wait;
    let mut found = Vec::<FoundServer>::new();
    let mut data = [0; 4096];
    while let Some(left) = end
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
    {
        socket.set_read_timeout(Some(left))?;
        let Ok((length, _)) = socket.recv_from(&mut data) else {
            break;
        };
        if let Ok(server) = serde_json::from_slice::<FoundServer>(&data[..length])
            && !server.id.is_empty()
            && address_candidates(&server.address).is_ok()
            && found.iter().all(|known| known.id != server.id)
        {
            found.push(server);
        }
    }
    Ok(found)
}

pub fn tls_config() -> TlsConfig {
    TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(CRYPTO.clone())
        .build()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidAddress(String),
    Unreachable { host: String, reason: String },
    NotJellyfin(String),
    Redirected(String),
    Unauthorized,
    Forbidden,
    NotFound,
    Server { status: u16, message: String },
    Unreadable(String),
    Refused(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidAddress(address) => {
                f.write_str(&t!("\"%{address}\" is not a valid server address.", address = address))
            }
            Self::Unreachable { host, reason } => {
                f.write_str(&t!("Could not reach %{host}: %{reason}.", host = host, reason = reason))
            }
            Self::NotJellyfin(host) => {
                f.write_str(&t!("%{host} answered, but it is not a Jellyfin server.", host = host))
            }
            Self::Redirected(host) => f.write_str(&t!(
                "The server redirects to %{host}. Add the server again with that address.",
                host = host
            )),
            Self::Unauthorized => f.write_str(t!("The sign-in was not accepted. Sign in again.")),
            Self::Forbidden => f.write_str(t!("Your account is not allowed to do this.")),
            Self::NotFound => f.write_str(t!("The server could not find this item.")),
            Self::Server { status, message } if message.is_empty() => {
                f.write_str(&t!("The server failed with error %{status}.", status = status))
            }
            Self::Server { status, message } => f.write_str(&t!(
                "The server failed with error %{status}: %{message}",
                status = status,
                message = message
            )),
            Self::Unreadable(reason) => f.write_str(&t!(
                "The server sent an answer that could not be read: %{reason}.",
                reason = reason
            )),
            Self::Refused(reason) => f.write_str(&t!("The request was refused: %{reason}.", reason = reason)),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    /// Whether the server is not there. A proxy in front of it says so with a number of its own, and Jellyfin sends 503
    /// while it starts.
    pub fn is_away(&self) -> bool {
        matches!(
            self,
            Self::Unreachable { .. }
                | Self::Server {
                    status: 502..=504 | 520..=530,
                    ..
                }
        )
    }

    /// Whether an answer did not come in time.
    pub(crate) fn is_late(&self) -> bool {
        matches!(self, Self::Unreachable { reason, .. } if reason == t(TOO_LATE))
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, PartialEq, Eq)]
pub struct Session {
    pub user_id: String,
    pub user_name: String,
    pub token: String,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("user_id", &self.user_id)
            .finish_non_exhaustive()
    }
}

struct CollectionIndex {
    user: String,
    /// `Inner::collection_edits` when the app began to ask.
    edits: usize,
    created: std::time::Instant,
    items: std::collections::HashMap<String, Vec<Item>>,
    /// The collections whose titles are not in here yet.
    left: Vec<Item>,
}

struct Inner {
    base: Url,
    device_id: String,
    device_name: ArcSwapOption<String>,
    session: ArcSwapOption<Session>,
    collections: ArcSwapOption<CollectionIndex>,
    /// How many times the app has changed a collection. An index from before that is wrong.
    collection_edits: AtomicUsize,
    /// The one that a page has begun and that nobody has waited for. The next page goes on with it.
    unfinished: Mutex<Option<CollectionIndex>>,
    // An edit reads the whole object and sends it back. Two at once would undo each other.
    editing: Mutex<()>,
    is_away: AtomicBool,
    disk: ArcSwapOption<Disk>,
    line: Line,
}

/// Where a picture is on the disk, by its address on the server.
type Disk = Box<dyn Fn(&Url) -> Option<PathBuf> + Send + Sync>;

#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
    agent: Agent,
    is_closed: Arc<AtomicBool>,
    /// Asks the server although it was away.
    is_probe: bool,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.inner.base.as_str())
            .finish_non_exhaustive()
    }
}

/// `silence` is how long a connection may be without a byte.
fn agent(silence: Option<Duration>) -> Agent {
    let config = Agent::config_builder()
        .user_agent(USER_AGENT)
        .tls_config(tls_config())
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(6)))
        .timeout_recv_response(Some(silence.unwrap_or(Duration::from_secs(60))))
        .timeout_recv_body(Some(Duration::from_secs(120)))
        .timeout_per_read(silence)
        .build();
    Agent::with_parts(config, ech::EchConnector::default(), DefaultResolver::default())
}

pub fn address_candidates(address: &str) -> Result<Vec<Url>> {
    let invalid = || Error::InvalidAddress(address.trim().to_owned());
    let trimmed = address.trim();
    let (typed, rest) = match trimmed.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => (Some("http"), rest),
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") => (Some("https"), rest),
        Some(_) => return Err(invalid()),
        None => (None, trimmed),
    };
    let parse = |scheme: &str| {
        let mut url = Url::parse(&format!("{scheme}://{rest}")).map_err(|_| invalid())?;
        if url.host_str().is_none_or(str::is_empty) || !url.username().is_empty() || url.password().is_some() {
            return Err(invalid());
        }
        url.set_query(None);
        url.set_fragment(None);
        let path = url.path().trim_end_matches('/');
        let path = path.strip_suffix("/index.html").unwrap_or(path);
        let path = format!("{}/", path.strip_suffix("/web").unwrap_or(path));
        url.set_path(&path);
        Ok(url)
    };
    let https = parse("https")?;
    let http = parse("http")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let has_port = authority.rsplit(']').next().is_some_and(|end| end.contains(':'));
    let mut default_port = http.clone();
    let _ = default_port.set_port(Some(8096));
    Ok(match (typed, has_port) {
        (Some("https"), _) => vec![https],
        (Some(_), true) => vec![http],
        (Some(_), false) => vec![http, default_port],
        (None, true) => vec![https, http],
        (None, false) => vec![https, default_port, http],
    })
}

impl Client {
    pub fn new(base: &str, device_id: &str) -> Result<Self> {
        Ok(Self::with_base(address_candidates(base)?.swap_remove(0), device_id))
    }

    fn with_base(base: Url, device_id: &str) -> Self {
        Self {
            inner: Arc::new(Inner {
                base,
                device_id: device_id.to_owned(),
                device_name: ArcSwapOption::empty(),
                session: ArcSwapOption::empty(),
                collections: ArcSwapOption::empty(),
                collection_edits: Default::default(),
                unfinished: Default::default(),
                editing: Mutex::new(()),
                is_away: AtomicBool::new(false),
                disk: ArcSwapOption::empty(),
                line: Line::default(),
            }),
            agent: agent(None),
            is_closed: Default::default(),
            is_probe: false,
        }
    }

    /// The same session with connections of its own, which can be closed without the others.
    pub fn apart(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            agent: agent(None),
            is_closed: Default::default(),
            is_probe: false,
        }
    }

    /// Like `apart`, but its requests go out also while the server is away.
    pub fn probe(&self) -> Self {
        Self {
            is_probe: true,
            ..self.apart()
        }
    }

    /// The server does not answer. Until it does, every request fails at once, so that nothing waits for the time limit.
    pub fn set_away(&self, is_away: bool) {
        self.inner.is_away.store(is_away, Ordering::Release);
    }

    pub fn is_away(&self) -> bool {
        self.inner.is_away.load(Ordering::Acquire)
    }

    pub(crate) fn no_answer(&self) -> Error {
        Error::Unreachable {
            host: host_of(self.base_url()),
            reason: t!("it does not answer").to_owned(),
        }
    }

    /// `fetch` takes these files when the server does not answer.
    pub(crate) fn set_disk(&self, disk: Disk) {
        self.inner.disk.store(Some(Arc::new(disk)));
    }

    /// Ends the requests of this client and its clones. One that still connects fails when the server has answered or
    /// after the time limit. They cannot be used after that.
    pub fn close(&self) {
        self.is_closed.store(true, Ordering::Release);
        self.agent.clone().shutdown();
    }

    pub fn is_closed(&self) -> bool {
        self.is_closed.load(Ordering::Acquire)
    }

    pub fn connect(address: &str, device_id: &str) -> Result<(Self, PublicInfo)> {
        let mut failure = None;
        for candidate in address_candidates(address)? {
            let mut client = Self::with_base(candidate, device_id);
            for _ in 0..=MAX_REDIRECTS {
                let info_url = client.resolve("System/Info/Public")?;
                let mut response = match client.send_once(&Method::GET, &info_url, None, false, None) {
                    Ok(response) => response,
                    // Plain http would show the name that the server wants to hide.
                    Err(error) if ech::hides_name(&info_url) => return Err(error),
                    Err(error) => {
                        failure.get_or_insert(error);
                        break;
                    }
                };
                if let Some(target) = redirect_target(&info_url, &response) {
                    let downgraded = info_url.scheme() == "https" && target.scheme() != "https";
                    let Some(path) = target.path().strip_suffix("System/Info/Public").filter(|_| !downgraded) else {
                        failure = Some(Error::Redirected(host_of(&target)));
                        break;
                    };
                    let mut base = target.clone();
                    base.set_query(None);
                    base.set_path(path);
                    client = Self::with_base(base, device_id);
                    continue;
                }
                let info: Option<PublicInfo> = check(&mut response)
                    .and_then(|()| read_text(&mut response))
                    .ok()
                    .and_then(|text| serde_json::from_str(&text).ok());
                if let Some(info) = info.filter(|info| !info.id.is_empty()) {
                    return Ok((client, info));
                }
                failure = Some(Error::NotJellyfin(host_of(&info_url)));
                break;
            }
        }
        Err(failure.unwrap_or_else(|| Error::InvalidAddress(address.to_owned())))
    }

    pub fn base_url(&self) -> &Url {
        &self.inner.base
    }

    pub fn device_id(&self) -> &str {
        &self.inner.device_id
    }

    pub fn set_device_name(&self, name: &str) {
        let name = name.trim();
        let name = (!name.is_empty()).then(|| Arc::new(name.to_owned()));
        self.inner.device_name.store(name);
    }

    pub fn session(&self) -> Option<Arc<Session>> {
        self.inner.session.load_full()
    }

    pub fn set_session(&self, session: Option<Session>) {
        self.inner.session.store(session.map(Arc::new));
        self.forget_collections();
    }

    fn forget_collections(&self) {
        self.inner.collection_edits.fetch_add(1, Ordering::AcqRel);
        self.inner.collections.store(None);
    }

    pub fn user_id(&self) -> Result<String> {
        self.session().map(|s| s.user_id.clone()).ok_or(Error::Unauthorized)
    }

    pub(crate) fn authorization(&self) -> String {
        let device_id = header_safe(&self.inner.device_id);
        let device_name = self.inner.device_name.load();
        let device_name = header_safe(device_name.as_deref().unwrap_or(&COMPUTER_NAME));
        let version = env!("CARGO_PKG_VERSION");
        let token = self
            .session()
            .map(|s| format!(", Token=\"{}\"", header_safe(&s.token)))
            .unwrap_or_default();
        format!(
            "MediaBrowser Client=\"Kasafin\", Device=\"{device_name}\", DeviceId=\"{device_id}\", Version=\"{version}\"{token}"
        )
    }

    pub fn owns(&self, url: &Url) -> bool {
        url.origin() == self.inner.base.origin()
            && url.path().starts_with(self.inner.base.path())
            && url.username().is_empty()
            && url.password().is_none()
    }

    pub fn resolve(&self, path: &str) -> Result<Url> {
        let refused = || Error::Refused(t!("the path leads outside the Jellyfin server").to_owned());
        let path = path.strip_prefix('/').unwrap_or(path);
        let mut decoded = path.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
        while decoded.contains("%25") {
            decoded = decoded.replace("%25", "%");
        }
        let decoded = decoded.replace("%2e", ".").replace("%2f", "/").replace("%5c", "\\");
        if path.starts_with('/')
            || path.chars().any(char::is_control)
            || decoded.contains('\\')
            || decoded.split('/').any(|part| matches!(part, "." | ".."))
        {
            return Err(refused());
        }
        let url = self.inner.base.join(&format!("./{path}")).map_err(|_| refused())?;
        if self.owns(&url) { Ok(url) } else { Err(refused()) }
    }

    fn send_once(
        &self,
        method: &Method,
        url: &Url,
        body: Option<(&str, &[u8])>,
        auth: bool,
        relayed: Option<&str>,
    ) -> Result<Response<ureq::Body>> {
        if self.is_away() && !self.is_probe {
            return Err(self.no_answer());
        }
        let mut request = Request::builder()
            .method(method)
            .uri(url.as_str())
            .header(header::ACCEPT, "*/*");
        if auth && self.owns(url) {
            request = request.header(header::AUTHORIZATION, self.authorization());
        }
        if let Some(range) = relayed {
            request = request.header(header::ACCEPT_ENCODING, "identity");
            if !range.is_empty() {
                request = request.header(header::RANGE, range);
            }
        }
        let invalid = |_| Error::Refused(t!("the address is not valid").to_owned());
        let result = if matches!(*method, Method::GET | Method::HEAD | Method::DELETE) {
            let request = request.body(()).map_err(invalid)?;
            let config = self.agent.configure_request(request);
            let config = if relayed.is_some() {
                config.timeout_recv_body(None)
            } else {
                config
            };
            self.agent.run(config.build())
        } else {
            if let Some((mime, _)) = body {
                request = request.header(header::CONTENT_TYPE, mime);
            }
            self.agent.run(
                request
                    .body(body.map(|(_, bytes)| bytes).unwrap_or_default())
                    .map_err(invalid)?,
            )
        };
        result.map_err(|error| Error::Unreachable {
            host: host_of(url),
            reason: match error {
                ureq::Error::Timeout(_) => t(TOO_LATE).to_owned(),
                ureq::Error::HostNotFound => t!("the address does not exist").to_owned(),
                ureq::Error::ConnectionFailed => t!("the connection was refused").to_owned(),
                other => other.to_string().trim_end_matches('.').to_owned(),
            },
        })
    }

    fn follow(
        &self,
        method: &Method,
        mut url: Url,
        body: Option<(&str, &[u8])>,
        leave: bool,
        relayed: Option<&str>,
    ) -> Result<(Url, Response<ureq::Body>)> {
        for _ in 0..=MAX_REDIRECTS {
            let response = self.send_once(method, &url, body, true, relayed)?;
            let Some(target) = redirect_target(&url, &response) else {
                return Ok((url, response));
            };
            if !leave && !self.owns(&target) {
                return Err(Error::Redirected(host_of(&target)));
            }
            url = target;
        }
        Err(Error::Unreachable {
            host: host_of(&url),
            reason: t!("it redirects in a loop").to_owned(),
        })
    }

    pub fn fetch(&self, url: &str) -> Result<Vec<u8>> {
        let url = Url::parse(url).map_err(|_| Error::InvalidAddress(url.to_owned()))?;
        let answer = self.follow(&Method::GET, url.clone(), None, true, None);
        let answer = answer.and_then(|(from, mut response)| check(&mut response).map(|()| (from, response)));
        if answer.as_ref().is_err_and(Error::is_away)
            && let Some(file) = self.inner.disk.load().as_ref().and_then(|disk| disk(&url))
            && let Ok(bytes) = std::fs::read(file)
        {
            return Ok(bytes);
        }
        let (url, mut response) = answer?;
        // The length is missing if the answer was compressed on its way.
        let is_plain = response.body().content_length().is_some();
        let mut body = response.body_mut().with_config().limit(MAX_BODY).reader();
        let mut bytes = Vec::new();
        let read = if is_plain && self.owns(&url) {
            self.line().read_picture(body).map(|read| bytes = read)
        } else {
            body.read_to_end(&mut bytes).map(drop)
        };
        read.map_err(|e| Error::Unreadable(e.to_string()))?;
        // A body without a length looks complete after `close`.
        if self.is_closed() {
            return Err(Error::Unreadable(t!("the connection was closed").to_owned()));
        }
        Ok(bytes)
    }

    pub fn stream(&self, url: &str) -> Result<Stream> {
        let url = Url::parse(url).map_err(|_| Error::InvalidAddress(url.to_owned()))?;
        let (url, mut response) = self.follow(&Method::HEAD, url, None, true, None)?;
        if response.status().as_u16() != 405 {
            check(&mut response)?;
        }
        let headers = match self.session() {
            Some(s) if self.owns(&url) => {
                vec![(
                    "Authorization".to_owned(),
                    format!("MediaBrowser Token=\"{}\"", header_safe(&s.token)),
                )]
            }
            _ => Vec::new(),
        };
        Ok(Stream {
            url: url.into(),
            headers,
        })
    }

    fn call(&self, method: Method, path: &str, query: &[(&str, &str)], body: Option<&Value>) -> Result<String> {
        let mut url = self.resolve(path)?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let body = body.map(Value::to_string);
        let (_, mut response) = self.follow(
            &method,
            url,
            body.as_deref().map(|text| ("application/json", text.as_bytes())),
            false,
            None,
        )?;
        check(&mut response)?;
        read_text(&mut response)
    }

    fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        let text = self.call(Method::GET, path, query, None)?;
        serde_json::from_str(&text).map_err(|e| Error::Unreadable(e.to_string()))
    }

    fn post<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)], body: Option<&Value>) -> Result<T> {
        let text = self.call(Method::POST, path, query, body)?;
        serde_json::from_str(&text).map_err(|e| Error::Unreadable(e.to_string()))
    }

    pub fn request(&self, method: &str, path: &str, query: &[(String, String)], body: Option<&Value>) -> Result<Value> {
        let method = match method.to_ascii_uppercase().as_str() {
            "GET" => Method::GET,
            "POST" => Method::POST,
            "PUT" => Method::PUT,
            "DELETE" => Method::DELETE,
            other => return Err(Error::Refused(format!("{other} is not supported"))),
        };
        let session = self.session().ok_or(Error::Unauthorized)?;
        let fill = |text: &str| text.replace("{userId}", &session.user_id);
        let path = fill(path);
        let route = path.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
        let first = route.split('/').find(|part| !part.is_empty()).unwrap_or_default();
        if route.contains('%')
            || matches!(first, "auth" | "quickconnect" | "startup" | "socket" | "devices")
            || ["authenticate", "password", "forgot"]
                .iter()
                .any(|word| route.contains(word))
        {
            return Err(Error::Refused("plugins cannot use sign-in requests".to_owned()));
        }
        let query: Vec<_> = query.iter().map(|(key, value)| (key.as_str(), fill(value))).collect();
        let query: Vec<_> = query.iter().map(|(key, value)| (*key, value.as_str())).collect();
        let body = body.map(|value| serde_json::from_str(&fill(&value.to_string())).unwrap_or(Value::Null));
        let text = self.call(method, &path, &query, body.as_ref())?;
        let text = if session.token.is_empty() {
            text
        } else {
            text.replace(&session.token, "")
        };
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }
}

fn header_safe(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn host_of(url: &Url) -> String {
    let host = url.host_str().unwrap_or(t!("the server"));
    url.port()
        .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"))
}

fn redirect_target(from: &Url, response: &Response<ureq::Body>) -> Option<Url> {
    if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
        return None;
    }
    let target = from
        .join(response.headers().get(header::LOCATION)?.to_str().ok()?)
        .ok()?;
    matches!(target.scheme(), "http" | "https").then_some(target)
}

fn read_text(response: &mut Response<ureq::Body>) -> Result<String> {
    response
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_to_string()
        .map_err(|e| Error::Unreadable(e.to_string()))
}

fn check(response: &mut Response<ureq::Body>) -> Result<()> {
    match response.status().as_u16() {
        200..=299 => Ok(()),
        401 => Err(Error::Unauthorized),
        403 => Err(Error::Forbidden),
        404 => Err(Error::NotFound),
        status => {
            let text = response
                .body_mut()
                .with_config()
                .limit(1 << 16)
                .read_to_string()
                .unwrap_or_default();
            let text = text.trim();
            let message = if text.starts_with(['<', '{']) {
                String::new()
            } else {
                text.chars().take(200).collect()
            };
            Err(Error::Server { status, message })
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
