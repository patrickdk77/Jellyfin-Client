#![allow(dead_code)]

use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use jfc_plugins::*;
use serde_json::{Value, json};
use tempfile::TempDir;

#[derive(Default)]
pub struct FakeHost {
    pub requests: Mutex<Vec<HostRequest>>,
    pub commands: Mutex<Vec<HostCommand>>,
    pub held: Mutex<Vec<Completion>>,
    pub hold: Mutex<bool>,
}

impl Host for FakeHost {
    fn request(&self, _: &str, request: HostRequest, done: Completion) {
        self.requests.lock().unwrap().push(request.clone());
        if *self.hold.lock().unwrap() {
            self.held.lock().unwrap().push(done);
            return;
        }
        thread::spawn(move || match request {
            HostRequest::Api(api) if api.path.contains("missing") => done.reject("Not found"),
            HostRequest::Api(api) if api.path.contains("secret") => {
                done.resolve(Content::Json(
                    r#"{"url":"http://s/x?api_key=hunter2&a=1","AccessToken":"hunter2"}"#.into(),
                ));
            }
            HostRequest::Api(api) => done.resolve(Content::Json(json!({ "path": api.path }).to_string())),
            HostRequest::Http(http) if http.url.contains("large") => {
                done.resolve(Content::Http(HttpResponse {
                    status: 200,
                    headers: vec![],
                    body: vec![b'a'; 5 << 20],
                }));
            }
            HostRequest::Http(_) => done.resolve(Content::Http(HttpResponse {
                status: 201,
                headers: vec![("X-Test".into(), "yes".into())],
                body: br#"{"rating":8.5}"#.to_vec(),
            })),
            HostRequest::Queue => done.resolve(Content::Json(r#"[{"Id":"q1"}]"#.into())),
            HostRequest::Dialog { .. } => done.resolve(Content::Json(r#""yes""#.into())),
        });
    }

    fn command(&self, _: &str, command: HostCommand) {
        self.commands.lock().unwrap().push(command);
    }
}

pub struct Fixture {
    pub dir: TempDir,
    pub host: Arc<FakeHost>,
    pub engine: Engine,
    pub seen: Mutex<Vec<Message>>,
}

impl Fixture {
    pub fn new() -> Self {
        Self::with(|_| {})
    }

    pub fn with(change: impl FnOnce(&mut EngineConfig)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("plugins")).unwrap();
        let mut config = EngineConfig {
            cache_dir: Some(dir.path().join("cache")),
            event_budget: Duration::from_millis(100),
            ..EngineConfig::default()
        };
        change(&mut config);
        let host = Arc::new(FakeHost::default());
        let engine = Engine::new(host.clone(), config);
        Self {
            dir,
            host,
            engine,
            seen: Mutex::default(),
        }
    }

    pub fn folder(&self, id: &str) -> PathBuf {
        self.dir.path().join("plugins").join(id)
    }

    pub fn write(&self, id: &str, extra: Value, files: &[(&str, &str)]) {
        let folder = self.folder(id);
        fs::create_dir_all(&folder).unwrap();
        let mut manifest = json!({ "id": id, "name": id, "version": "1.0.0" });
        manifest
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        fs::write(folder.join("manifest.json"), manifest.to_string()).unwrap();
        for (name, code) in files {
            fs::create_dir_all(folder.join(name).parent().unwrap()).unwrap();
            fs::write(folder.join(name), code).unwrap();
        }
    }

    pub fn scan(&self) -> Vec<Result<PluginInfo, ScanError>> {
        self.engine.scan(&self.dir.path().join("plugins"))
    }

    pub fn start(&self, id: &str, permissions: &[&str], code: &str) {
        self.write(id, json!({ "permissions": permissions }), &[("index.ts", code)]);
        self.enable(id);
    }

    pub fn enable(&self, id: &str) {
        let errors: Vec<_> = self.scan().into_iter().filter_map(Result::err).collect();
        assert!(errors.is_empty(), "{errors:?}");
        self.engine.enable(id).unwrap();
    }

    pub fn wait<T>(&self, mut pick: impl FnMut(&Message) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let mut seen = self.seen.lock().unwrap();
            seen.extend(self.engine.drain());
            if let Some(at) = seen.iter().position(|message| pick(message).is_some()) {
                let message = seen.remove(at);
                return pick(&message).unwrap();
            }
            assert!(Instant::now() < end, "Nothing matched in {seen:#?}");
            drop(seen);
            thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn log(&self, plugin: &str) -> String {
        self.wait(|message| match message {
            Message::Log { plugin: from, text, .. } if from == plugin => Some(text.clone()),
            Message::Error { plugin: from, message } if from == plugin => Some(format!("ERROR {message}")),
            Message::Disabled { plugin: from, reason } if from == plugin => Some(format!("DISABLED {reason:?}")),
            _ => None,
        })
    }

    pub fn disabled(&self, plugin: &str) -> Option<String> {
        self.wait(|message| match message {
            Message::Disabled { plugin: from, reason } if from == plugin => Some(reason.clone()),
            _ => None,
        })
    }

    pub fn registered(&self) -> (u64, Registration) {
        self.wait(|message| match message {
            Message::Register { id, registration, .. } => Some((*id, registration.clone())),
            Message::Error { message, .. } => panic!("{message}"),
            _ => None,
        })
    }

    pub fn until(&self, what: &str, mut check: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !check() {
            assert!(Instant::now() < end, "Timed out: {what}");
            thread::sleep(Duration::from_millis(2));
        }
    }
}
