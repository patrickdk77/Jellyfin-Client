use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use flume::{RecvTimeoutError, Sender};
use serde_json::{Value, json};

use crate::store::random_hex;

const RETRY: Duration = Duration::from_secs(15);
const MAX_FRAME: usize = 1 << 16;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    pub details: String,
    pub state: String,
    pub large_image: Option<String>,
    pub large_text: Option<String>,
    pub small_image: Option<String>,
    pub small_text: Option<String>,
    pub start: Option<u64>,
    pub end: Option<u64>,
    pub listening: bool,
}

impl Activity {
    fn payload(&self) -> Value {
        let text = |text: &str| Some(text.chars().take(128).collect::<String>()).filter(|t| t.chars().count() >= 2);
        let mut payload = json!({
            "type": if self.listening { 2 } else { 3 },
            "details": text(&self.details),
            "state": text(&self.state),
            "timestamps": { "start": self.start.map(|s| s * 1000), "end": self.end.map(|s| s * 1000) },
            "assets": {
                "large_image": self.large_image,
                "large_text": self.large_text.as_deref().and_then(text),
                "small_image": self.small_image,
                "small_text": self.small_text.as_deref().and_then(text),
            },
        });
        for part in ["/timestamps", "/assets", ""] {
            if let Some(Value::Object(fields)) = payload.pointer_mut(part) {
                fields.retain(|_, value| !value.is_null() && value.as_object().is_none_or(|o| !o.is_empty()));
            }
        }
        payload
    }
}

trait Pipe: Read + Write + Send {}
impl<T: Read + Write + Send> Pipe for T {}

pub struct Discord {
    activity: Sender<Option<Activity>>,
}

impl Discord {
    pub fn new(client_id: &str) -> Self {
        Self::with_paths(client_id, socket_paths())
    }

    fn with_paths(client_id: &str, paths: Vec<PathBuf>) -> Self {
        let (activity, wanted) = flume::unbounded::<Option<Activity>>();
        let client_id = client_id.to_owned();
        thread::spawn(move || {
            let mut pipe: Option<Box<dyn Pipe>> = None;
            let mut current: Option<Activity> = None;
            let mut sent = false;
            loop {
                match wanted.recv_timeout(RETRY) {
                    Ok(next) => {
                        let next = wanted.drain().last().unwrap_or(next);
                        sent &= next == current;
                        current = next;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                if sent {
                    continue;
                }
                if pipe.is_none() && current.is_some() {
                    pipe = paths.iter().find_map(|path| connect(path, &client_id).ok());
                }
                let Some(open) = &mut pipe else {
                    sent = current.is_none();
                    continue;
                };
                sent = set_activity(open, current.as_ref()).is_ok();
                if !sent {
                    pipe = None;
                }
            }
            if let Some(mut pipe) = pipe {
                let _ = set_activity(&mut pipe, None);
            }
        });
        Self { activity }
    }

    pub fn set(&self, activity: Activity) {
        let _ = self.activity.send(Some(activity));
    }

    pub fn clear(&self) {
        let _ = self.activity.send(None);
    }
}

#[cfg(windows)]
fn socket_paths() -> Vec<PathBuf> {
    (0..10)
        .map(|n| PathBuf::from(format!(r"\\.\pipe\discord-ipc-{n}")))
        .collect()
}

#[cfg(unix)]
fn socket_paths() -> Vec<PathBuf> {
    let base = ["XDG_RUNTIME_DIR", "TMPDIR"]
        .iter()
        .find_map(std::env::var_os)
        .unwrap_or_else(|| "/tmp".into());
    ["", "app/com.discordapp.Discord", "snap.discord"]
        .iter()
        .flat_map(|folder| {
            let dir = PathBuf::from(&base).join(folder);
            (0..10).map(move |n| dir.join(format!("discord-ipc-{n}")))
        })
        .collect()
}

fn connect(path: &PathBuf, client_id: &str) -> io::Result<Box<dyn Pipe>> {
    #[cfg(windows)]
    let mut pipe = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
    #[cfg(unix)]
    let mut pipe = {
        let pipe = std::os::unix::net::UnixStream::connect(path)?;
        pipe.set_read_timeout(Some(Duration::from_secs(5)))?;
        pipe.set_write_timeout(Some(Duration::from_secs(5)))?;
        pipe
    };
    exchange(&mut pipe, 0, &json!({ "v": 1, "client_id": client_id }))?;
    Ok(Box::new(pipe))
}

fn set_activity(pipe: &mut impl Pipe, activity: Option<&Activity>) -> io::Result<()> {
    let arguments = json!({ "pid": std::process::id(), "activity": activity.map(Activity::payload) });
    exchange(
        pipe,
        1,
        &json!({ "cmd": "SET_ACTIVITY", "args": arguments, "nonce": random_hex() }),
    )
}

fn write_frame(pipe: &mut impl Pipe, op: u32, body: &[u8]) -> io::Result<()> {
    let mut frame = op.to_le_bytes().to_vec();
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(body);
    pipe.write_all(&frame)?;
    pipe.flush()
}

fn read_frame(pipe: &mut impl Pipe) -> io::Result<(u32, Vec<u8>)> {
    let mut head = [0; 8];
    pipe.read_exact(&mut head)?;
    let [a, b, c, d, e, f, g, h] = head;
    let length = u32::from_le_bytes([e, f, g, h]) as usize;
    if length > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; length];
    pipe.read_exact(&mut body)?;
    Ok((u32::from_le_bytes([a, b, c, d]), body))
}

fn exchange(pipe: &mut impl Pipe, op: u32, message: &Value) -> io::Result<()> {
    write_frame(pipe, op, message.to_string().as_bytes())?;
    loop {
        match read_frame(pipe)? {
            (1, _) => return Ok(()),
            (3, body) => write_frame(pipe, 4, &body)?,
            _ => return Err(io::ErrorKind::ConnectionAborted.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_parts_are_left_out() {
        let activity = Activity {
            details: "Movie".into(),
            state: "x".into(),
            end: Some(5),
            ..Default::default()
        };
        assert_eq!(
            activity.payload(),
            json!({ "type": 3, "details": "Movie", "timestamps": { "end": 5000 } })
        );
        let long = Activity {
            details: "é".repeat(300),
            listening: true,
            ..Default::default()
        };
        assert_eq!(long.payload()["details"].as_str().unwrap().chars().count(), 128);
    }

    #[cfg(windows)]
    #[test]
    fn talks_to_a_fake_pipe_and_reconnects() {
        use std::fs::File;
        use std::os::windows::io::FromRawHandle;
        use std::ptr;

        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
        use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_TYPE_BYTE, PIPE_WAIT};

        let path = format!(r"\\.\pipe\jfc-core-test-{}", random_hex());
        let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
        let listen = move || unsafe {
            let handle = CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_WAIT,
                4,
                4096,
                4096,
                0,
                ptr::null(),
            );
            assert_ne!(handle, INVALID_HANDLE_VALUE);
            (handle as usize, File::from_raw_handle(handle))
        };
        let (seen, frames) = flume::unbounded();
        let first = listen();
        thread::spawn(move || {
            let mut next = Some(first);
            for round in 0..2 {
                let (handle, mut pipe) = next.take().unwrap_or_else(&listen);
                unsafe { ConnectNamedPipe(handle as _, ptr::null_mut()) };
                while let Ok((op, body)) = read_frame(&mut pipe) {
                    let body: Value = serde_json::from_slice(&body).unwrap();
                    let _ = seen.send((op, body));
                    if op == 1 && round == 0 {
                        next = Some(listen());
                        break;
                    }
                    write_frame(&mut pipe, 1, b"{}").unwrap();
                }
            }
        });
        let wait = || frames.recv_timeout(Duration::from_secs(10)).unwrap();
        let discord = Discord::with_paths("42", vec![path.into()]);
        discord.set(Activity {
            details: "One".into(),
            ..Default::default()
        });
        assert_eq!(wait(), (0, json!({ "v": 1, "client_id": "42" })));
        assert_eq!(wait().1["args"]["activity"]["details"], "One");
        thread::sleep(Duration::from_millis(200));
        discord.set(Activity {
            details: "Two".into(),
            ..Default::default()
        });
        assert_eq!(wait().0, 0);
        assert_eq!(wait().1["args"]["activity"]["details"], "Two");
        discord.clear();
        assert!(wait().1["args"]["activity"].is_null());
    }
}
