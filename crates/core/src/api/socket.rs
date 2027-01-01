use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::thread;
use std::time::{Duration, Instant};

use flume::{Receiver, RecvTimeoutError, Sender};
use rustls_platform_verifier::BuilderVerifierExt;
use serde::Deserialize;
use serde_json::Value;
use tungstenite::client::IntoClientRequest;
use tungstenite::http::header;
use tungstenite::{Connector, Message, WebSocket, client_tls_with_config, stream::MaybeTlsStream};

use super::ech::Hidden;
use super::*;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct LibraryChange {
    #[serde(deserialize_with = "lenient")]
    pub items_added: Vec<String>,
    #[serde(deserialize_with = "lenient")]
    pub items_updated: Vec<String>,
    #[serde(deserialize_with = "lenient")]
    pub items_removed: Vec<String>,
    #[serde(deserialize_with = "lenient")]
    pub folders_added_to: Vec<String>,
    #[serde(deserialize_with = "lenient")]
    pub folders_removed_from: Vec<String>,
    #[serde(deserialize_with = "lenient")]
    pub collection_folders: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct PlayRequest {
    #[serde(deserialize_with = "lenient")]
    pub item_ids: Vec<String>,
    #[serde(deserialize_with = "lenient")]
    pub play_command: String,
    #[serde(deserialize_with = "lenient")]
    pub start_index: Option<usize>,
    #[serde(deserialize_with = "lenient")]
    pub start_position_ticks: Option<i64>,
    #[serde(deserialize_with = "lenient")]
    pub media_source_id: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub audio_stream_index: Option<i32>,
    #[serde(deserialize_with = "lenient")]
    pub subtitle_stream_index: Option<i32>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct PlaystateRequest {
    #[serde(deserialize_with = "lenient")]
    pub command: String,
    #[serde(deserialize_with = "lenient")]
    pub seek_position_ticks: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct GeneralCommand {
    #[serde(deserialize_with = "lenient")]
    pub name: String,
    #[serde(deserialize_with = "lenient")]
    pub arguments: BTreeMap<String, String>,
}

#[derive(Clone, Debug)]
pub enum SocketEvent {
    Connected,
    Disconnected,
    SignedOut,
    LibraryChanged(LibraryChange),
    UserDataChanged(Vec<UserData>),
    Play(PlayRequest),
    Playstate(PlaystateRequest),
    Command(GeneralCommand),
    Other { kind: String, data: Value },
}

pub struct Socket {
    pub events: Receiver<SocketEvent>,
    _stop: Sender<()>,
}

enum Closed {
    Stopped,
    SignedOut,
    Lost,
}

impl Client {
    pub fn open_socket(&self) -> Socket {
        self.event_socket(true)
    }

    pub fn event_socket(&self, remote_control: bool) -> Socket {
        let (sender, events) = flume::unbounded();
        let (stop, stopped) = flume::bounded(0);
        let client = self.clone();
        thread::spawn(move || {
            let mut attempt = 0;
            loop {
                let opened = Instant::now();
                match client.run_socket(&sender, &stopped, remote_control) {
                    Closed::Stopped => return,
                    // A proxy that takes no such connections can refuse them with the same code.
                    Closed::SignedOut if matches!(client.me(), Err(Error::Unauthorized)) => {
                        let _ = sender.send(SocketEvent::SignedOut);
                        return;
                    }
                    Closed::Lost if opened.elapsed() > Duration::from_secs(60) => attempt = 0,
                    Closed::Lost | Closed::SignedOut => attempt += 1,
                }
                if stopped.recv_timeout(reconnect_delay(attempt)) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        });
        Socket { events, _stop: stop }
    }

    fn open_connection(&self) -> std::result::Result<WebSocket<MaybeTlsStream<TcpStream>>, Closed> {
        let mut url = self.resolve("socket").map_err(|_| Closed::Lost)?;
        let secure = url.scheme() == "https";
        let addresses = url.socket_addrs(|| None).map_err(|_| Closed::Lost)?;
        let _ = url.set_scheme(if secure { "wss" } else { "ws" });
        url.query_pairs_mut().append_pair("deviceId", self.device_id());
        let mut request = url.as_str().into_client_request().map_err(|_| Closed::Lost)?;
        let authorization = self.authorization().parse().map_err(|_| Closed::Lost)?;
        request.headers_mut().insert(header::AUTHORIZATION, authorization);
        request
            .headers_mut()
            .insert(header::USER_AGENT, header::HeaderValue::from_static(USER_AGENT));
        let open = || {
            let stream = addresses
                .iter()
                .flat_map(ToSocketAddrs::to_socket_addrs)
                .flatten()
                .find_map(|address| TcpStream::connect_timeout(&address, Duration::from_secs(6)).ok())
                .ok_or(ErrorKind::NotConnected)?;
            let _ = stream.set_nodelay(true);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));
            Ok(stream)
        };
        let hidden = match (url.host_str(), url.port_or_known_default()) {
            (Some(host), Some(port)) if secure => Hidden::find(host, port).map_err(|_| Closed::Lost)?,
            _ => None,
        };
        let hidden = match hidden {
            Some(hidden) => hidden.connect(open).map_err(|_| Closed::Lost)?,
            None => None,
        };
        let opened = if let Some(stream) = hidden {
            tungstenite::client(request, MaybeTlsStream::Rustls(stream))
        } else {
            let connector = if secure {
                let config = rustls::ClientConfig::builder_with_provider(CRYPTO.clone())
                    .with_safe_default_protocol_versions()
                    .and_then(BuilderVerifierExt::with_platform_verifier)
                    .map_err(|_| Closed::Lost)?
                    .with_no_client_auth();
                Connector::Rustls(Arc::new(config))
            } else {
                Connector::Plain
            };
            let stream = open().map_err(|_| Closed::Lost)?;
            client_tls_with_config(request, stream, None, Some(connector))
        };
        let (socket, _) = opened.map_err(|error| match error {
            tungstenite::HandshakeError::Failure(tungstenite::Error::Http(response))
                if matches!(response.status().as_u16(), 401 | 403) =>
            {
                Closed::SignedOut
            }
            _ => Closed::Lost,
        })?;
        let tcp = match socket.get_ref() {
            MaybeTlsStream::Plain(stream) => stream,
            MaybeTlsStream::Rustls(stream) => stream.get_ref(),
            _ => return Err(Closed::Lost),
        };
        let _ = tcp.set_read_timeout(Some(Duration::from_millis(500)));
        Ok(socket)
    }

    fn run_socket(&self, sender: &Sender<SocketEvent>, stopped: &Receiver<()>, remote_control: bool) -> Closed {
        let mut socket = match self.open_connection() {
            Ok(socket) => socket,
            Err(closed) => return closed,
        };
        // Another connection can have told the server already that this device is not controlled any more.
        if stopped.is_disconnected() {
            return Closed::Stopped;
        }
        // From here on no message gets lost, and the next request can take a slow server a while.
        if sender.send(SocketEvent::Connected).is_err() {
            return Closed::Stopped;
        }
        if remote_control {
            let _ = self.post_capabilities();
        }
        let mut keep_alive = Duration::from_secs(30);
        let mut last_sent = Instant::now();
        let mut last_heard = Instant::now();
        loop {
            if stopped.is_disconnected() || sender.is_disconnected() {
                let _ = socket.close(None);
                let _ = socket.flush();
                return Closed::Stopped;
            }
            if last_sent.elapsed() >= keep_alive {
                last_sent = Instant::now();
                if socket.send(Message::text(r#"{"MessageType":"KeepAlive"}"#)).is_err() {
                    break;
                }
            }
            if last_heard.elapsed() > keep_alive * 4 {
                break;
            }
            let text = match socket.read() {
                Ok(Message::Text(text)) => text,
                Ok(Message::Close(_)) => break,
                Ok(_) => {
                    last_heard = Instant::now();
                    continue;
                }
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    continue;
                }
                Err(_) => break,
            };
            last_heard = Instant::now();
            let Ok(mut message) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let data = message["Data"].take();
            let kind = message["MessageType"].as_str().unwrap_or_default();
            if kind == "ForceKeepAlive" {
                keep_alive = Duration::from_secs(data.as_u64().unwrap_or(60).clamp(10, 600) / 2);
                last_sent = Instant::now().checked_sub(keep_alive).unwrap_or_else(Instant::now);
                continue;
            }
            if let Some(event) = socket_event(kind, data) {
                let _ = sender.send(event);
            }
        }
        let _ = sender.send(SocketEvent::Disconnected);
        Closed::Lost
    }
}

fn reconnect_delay(attempt: u32) -> Duration {
    Duration::from_secs(1 << attempt.min(6)).min(Duration::from_secs(60))
}

fn socket_event(kind: &str, mut data: Value) -> Option<SocketEvent> {
    Some(match kind {
        "KeepAlive" | "" => return None,
        "LibraryChanged" => SocketEvent::LibraryChanged(serde_json::from_value(data).ok()?),
        "UserDataChanged" => {
            SocketEvent::UserDataChanged(serde_json::from_value(data["UserDataList"].take()).unwrap_or_default())
        }
        "Play" => SocketEvent::Play(serde_json::from_value(data).ok()?),
        "Playstate" => SocketEvent::Playstate(serde_json::from_value(data).ok()?),
        "GeneralCommand" => SocketEvent::Command(serde_json::from_value(data).ok()?),
        kind => SocketEvent::Other {
            kind: kind.to_owned(),
            data,
        },
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn delay_grows_and_is_capped() {
        let delays: Vec<_> = (0..9).map(|n| reconnect_delay(n).as_secs()).collect();
        assert_eq!(delays, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    }

    #[test]
    fn a_connection_that_nobody_wants_any_more_offers_nothing() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = Client::new(&format!("http://{}", listener.local_addr().unwrap()), "test").unwrap();
        let connect = |is_wanted: bool| {
            let socket = client.event_socket(true);
            let (stream, _) = listener.accept().unwrap();
            let kept = is_wanted.then_some(socket);
            let mut stream = tungstenite::accept(stream).unwrap();
            let time = Some(Duration::from_millis(1500));
            stream.get_ref().set_read_timeout(time).unwrap();
            // The end of the connection, or nothing while the app waits for an answer to the next request.
            let _ = stream.read();
            listener.set_nonblocking(true).unwrap();
            let has_asked = listener.accept().is_ok();
            listener.set_nonblocking(false).unwrap();
            drop(kept);
            has_asked
        };
        assert!(!connect(false));
        assert!(connect(true));
    }

    #[test]
    fn remote_control_messages_are_read() {
        let play = json!({ "ItemIds": ["a", "b"], "PlayCommand": "PlayNow", "StartPositionTicks": null });
        let Some(SocketEvent::Play(play)) = socket_event("Play", play) else {
            panic!()
        };
        assert_eq!((play.item_ids.len(), play.play_command.as_str()), (2, "PlayNow"));

        let changed = json!({ "UserId": "u", "UserDataList": [{ "ItemId": "a", "Played": true, "Rating": "broken" }] });
        let Some(SocketEvent::UserDataChanged(changed)) = socket_event("UserDataChanged", changed) else {
            panic!()
        };
        assert!(changed[0].played && changed[0].item_id == "a");

        let volume = json!({ "Name": "SetVolume", "Arguments": { "Volume": "40" } });
        let Some(SocketEvent::Command(volume)) = socket_event("GeneralCommand", volume) else {
            panic!()
        };
        assert_eq!(volume.arguments["Volume"], "40");
        assert!(socket_event("KeepAlive", Value::Null).is_none());
    }
}
