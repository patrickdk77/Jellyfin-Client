use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use super::*;
use crate::store::random_hex;

const MAX_HEAD: usize = 16 << 10;

pub struct Relay {
    client: Client,
    address: SocketAddr,
    prefix: String,
    stopped: Arc<AtomicBool>,
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_secs(1));
    }
}

impl Relay {
    pub fn url(&self, url: &str) -> Option<String> {
        let path = url.strip_prefix(self.client.base_url().as_str())?;
        Some(format!("http://{}{}{path}", self.address, self.prefix))
    }
}

impl Client {
    pub fn open_relay(&self) -> io::Result<Relay> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let relay = Relay {
            client: self.clone(),
            address: listener.local_addr()?,
            prefix: format!("/{}/", random_hex()),
            stopped: Arc::default(),
        };
        let (client, prefix, stopped) = (self.clone(), relay.prefix.clone(), relay.stopped.clone());
        thread::spawn(move || {
            for connection in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(connection) = connection else { continue };
                let (client, prefix) = (client.clone(), prefix.clone());
                thread::spawn(move || client.relay(connection, &prefix));
            }
        });
        Ok(relay)
    }

    fn relay(&self, mut connection: TcpStream, prefix: &str) -> io::Result<()> {
        connection.set_read_timeout(Some(Duration::from_secs(10)))?;
        connection.set_nodelay(true)?;
        let mut head = Vec::new();
        let mut chunk = [0; 2048];
        while !head.windows(4).any(|end| end == b"\r\n\r\n") {
            let read = connection.read(&mut chunk)?;
            if read == 0 || head.len() > MAX_HEAD {
                return Ok(());
            }
            head.extend_from_slice(&chunk[..read]);
        }
        let head = String::from_utf8_lossy(&head);
        let mut lines = head.lines();
        let mut first = lines.next().unwrap_or_default().split(' ');
        let method = match first.next() {
            Some("GET") => Method::GET,
            Some("HEAD") => Method::HEAD,
            _ => return refuse(&mut connection, "405 Method Not Allowed"),
        };
        let path = first.next().and_then(|target| target.strip_prefix(prefix));
        let Some(url) = path.and_then(|path| self.resolve(path).ok()) else {
            return refuse(&mut connection, "404 Not Found");
        };
        let range = lines
            .filter_map(|line| line.split_once(':'))
            .find_map(|(name, value)| name.eq_ignore_ascii_case("range").then_some(value.trim()));
        let Ok((_, response)) = self.follow(&method, url, None, true, Some(range.unwrap_or_default())) else {
            return refuse(&mut connection, "502 Bad Gateway");
        };
        let mut answer = format!("HTTP/1.1 {}\r\nConnection: close\r\n", response.status().as_u16()).into_bytes();
        for name in [
            header::CONTENT_TYPE,
            header::CONTENT_LENGTH,
            header::CONTENT_RANGE,
            header::ACCEPT_RANGES,
        ] {
            if let Some(value) = response.headers().get(&name) {
                answer.extend_from_slice(format!("{name}: ").as_bytes());
                answer.extend_from_slice(value.as_bytes());
                answer.extend_from_slice(b"\r\n");
            }
        }
        answer.extend_from_slice(b"\r\n");
        connection.write_all(&answer)?;
        if method == Method::GET {
            let mut body = self.line().count(response.into_body().into_reader());
            io::copy(&mut body, &mut connection)?;
        }
        Ok(())
    }
}

fn refuse(connection: &mut TcpStream, status: &str) -> io::Result<()> {
    connection.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes())
}
