use base64::{Engine, engine::general_purpose::STANDARD};
use jfc_text::t;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use std::{error::Error, io::Write, process::Command, time::Duration};
#[cfg(windows)]
use std::{fs, io::Read, os::windows::fs::OpenOptionsExt};

#[cfg(windows)]
pub struct Installer {
    _lock: fs::File,
    path: tempfile::TempPath,
}

#[cfg(target_os = "linux")]
pub struct Installer(Vec<u8>);

#[cfg(all(windows, not(target_arch = "aarch64")))]
const TARGET: (&str, &str, &str) = ("latest.json", "windows-x86_64", "x64-setup.exe");
#[cfg(all(windows, target_arch = "aarch64"))]
const TARGET: (&str, &str, &str) = ("latest-arm64.json", "windows-aarch64", "arm64-setup.exe");
#[cfg(all(target_os = "linux", not(target_arch = "aarch64")))]
const TARGET: (&str, &str, &str) = ("latest-linux.json", "linux-x86_64", "amd64.deb");
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const TARGET: (&str, &str, &str) = ("latest-linux-arm64.json", "linux-aarch64", "arm64.deb");
#[cfg(target_os = "linux")]
pub const INSTALLED: &str = "/usr/lib/jellyfin-client/jellyfin-client";

const RELEASES: &str = "https://github.com/thororen1234/Kasafin/releases";
const LEGACY_RELEASES: &str = "https://github.com/thororen1234/Jellyfin-Client/releases";
pub const KEY: Option<&str> = option_env!("JFC_UPDATE_PUBLIC_KEY");

#[derive(Clone)]
pub struct Update {
    pub version: Version,
    url: String,
    signature: String,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(jfc_core::api::tls_config())
        .timeout_global(Some(Duration::from_secs(180)))
        .build()
        .into()
}

impl Update {
    pub fn check() -> Result<Option<Self>, Box<dyn Error>> {
        #[cfg(target_os = "linux")]
        if std::env::current_exe()? != std::path::Path::new(INSTALLED) {
            return Ok(None);
        }
        let agent = agent();
        let mut response = match agent.get(format!("{RELEASES}/latest/download/{}", TARGET.0)).call() {
            Err(ureq::Error::StatusCode(404)) => agent
                .get(format!("{LEGACY_RELEASES}/latest/download/{}", TARGET.0))
                .call()?,
            result => result?,
        };
        let data = response.body_mut().with_config().limit(64 * 1024).read_to_vec()?;
        let update = Self::parse(&data)?;
        Ok((update.version > Version::parse(env!("CARGO_PKG_VERSION"))?).then_some(update))
    }

    fn parse(data: &[u8]) -> Result<Self, Box<dyn Error>> {
        let manifest: serde_json::Value = serde_json::from_slice(data)?;
        let version = Version::parse(manifest["version"].as_str().ok_or(t!("Missing version"))?)?;
        let platform = &manifest["platforms"][TARGET.1];
        let url = platform["url"].as_str().ok_or(t!("Missing URL"))?;
        let suffix = format!("{version}-{}", TARGET.2);
        let current = format!("{RELEASES}/download/v{version}/Kasafin-{suffix}");
        let legacy = format!("{LEGACY_RELEASES}/download/v{version}/Jellyfin-Client-{suffix}");
        if (url != current && url != legacy) || !version.pre.is_empty() || !version.build.is_empty() {
            return Err(t!("Invalid release").into());
        }
        Ok(Self {
            version,
            url: url.to_owned(),
            signature: platform["signature"].as_str().ok_or(t!("Missing signature"))?.into(),
        })
    }

    fn verify(&self, bytes: &[u8], key: &str) -> Result<(), Box<dyn Error>> {
        let public = PublicKey::decode(&String::from_utf8(STANDARD.decode(key.trim())?)?)?;
        let signature = Signature::decode(&String::from_utf8(STANDARD.decode(self.signature.trim())?)?)?;
        public.verify(bytes, &signature, false)?;
        if signature.trusted_comment().split('\t').next_back() != Some(format!("version:{}", self.version).as_str()) {
            return Err(t!("Installer version does not match the release").into());
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub fn download(&self) -> Result<Installer, Box<dyn Error>> {
        let bytes = agent()
            .get(&self.url)
            .call()?
            .body_mut()
            .with_config()
            .limit(256 * 1024 * 1024)
            .read_to_vec()?;
        self.verify(&bytes, KEY.ok_or(t!("Missing update key"))?)?;
        Ok(Installer(bytes))
    }

    #[cfg(windows)]
    pub fn download(&self) -> Result<Installer, Box<dyn Error>> {
        let mut response = agent().get(&self.url).call()?;
        let mut file = tempfile::Builder::new()
            .prefix("jellyfin-update-")
            .suffix(".exe")
            .tempfile()?;
        let mut reader = response.body_mut().with_config().limit(256 * 1024 * 1024).reader();
        std::io::copy(&mut reader, &mut file)?;
        file.flush()?;
        let path = file.into_temp_path();
        let mut lock = fs::OpenOptions::new().read(true).share_mode(1).open(&path)?;
        let mut bytes = Vec::new();
        lock.read_to_end(&mut bytes)?;
        self.verify(&bytes, KEY.ok_or(t!("Missing update key"))?)?;
        Ok(Installer { _lock: lock, path })
    }
}

impl Installer {
    #[cfg(target_os = "linux")]
    pub fn install(&self) -> std::io::Result<()> {
        let script = r#"set -e
            dir=$(mktemp -d)
            trap 'rm -rf "$dir"' EXIT
            chmod 755 "$dir"
            cat > "$dir/jellyfin-client.deb"
            DEBIAN_FRONTEND=noninteractive apt-get install -y "$dir/jellyfin-client.deb""#;
        let mut child = Command::new("pkexec")
            .args(["/bin/sh", "-c", script])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| std::io::Error::other(format!("pkexec: {e}")))?;
        let sent = child.stdin.take().unwrap().write_all(&self.0);
        match child.wait()?.code() {
            Some(0) => sent,
            Some(126) => Err(std::io::Error::other(t!("The password was not entered"))),
            _ => Err(std::io::Error::other(t!("The package could not be installed"))),
        }
    }

    #[cfg(windows)]
    pub fn install(&self) -> std::io::Result<()> {
        Command::new(self.path.as_os_str())
            .arg("/S")
            .arg(format!("/UPDATEPID={}", std::process::id()))
            .spawn()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_before_and_after_the_rename() {
        for (repo, file, valid) in [
            ("Jellyfin-Client", "Jellyfin-Client-1.2.3", true),
            ("Kasafin", "Kasafin-1.2.3", true),
            ("Other", "Kasafin-1.2.3", false),
            ("Kasafin", "Kasafin-1.2.4", false),
            ("Kasafin", "other", false),
        ] {
            let url = format!(
                "https://github.com/thororen1234/{repo}/releases/download/v1.2.3/{file}-{}",
                TARGET.2
            );
            let manifest = serde_json::json!({
                "version": "1.2.3",
                "platforms": { (TARGET.1): { "url": url, "signature": "test" } }
            });
            assert_eq!(Update::parse(manifest.to_string().as_bytes()).is_ok(), valid, "{url}");
        }
    }

    #[test]
    #[ignore = "requires a signed release"]
    fn signed_release() {
        let dir = std::env::var("JFC_VERIFY_RELEASE").unwrap();
        let dir = std::path::Path::new(&dir);
        let update = Update::parse(&std::fs::read(dir.join(TARGET.0)).unwrap()).unwrap();
        assert_eq!(update.version.to_string(), env!("CARGO_PKG_VERSION"));
        let mut bytes = std::fs::read(dir.join(update.url.rsplit('/').next().unwrap())).unwrap();
        update.verify(&bytes, KEY.unwrap()).unwrap();
        bytes[0] ^= 1;
        assert!(update.verify(&bytes, KEY.unwrap()).is_err());
    }

    #[test]
    fn tauri_signature_binds_version_and_contents() {
        let key = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDg3NEM0MEQ3MEE5NjJDNEUKUldST0xKWUsxMEJNaHlEanhyOGFTSVdURGFQWjI3SDdtYWdBMitLOHdaQzZ5V3hYMDdiRmhPeisK";
        let mut update=Update{version:Version::new(0,2,0),url:String::new(),signature:"dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVST0xKWUsxMEJNaHpVU0RqUzl3SnM1bmdBLzRqVGhuSUxnMW9MNXJyem42WlNwUlRmUWVOYTFQem5uVnhRNFpZa1JBS0lmUWFPTVNsb3pxWWFwMjYvQThHbCs1SldSRVFBPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3OTYwMjg5CWZpbGU6cHJvYmUuZXhlCXZlcnNpb246MC4yLjAKVVZaSE9wUWZKREpxbnI4bkM0TkNTM2d2UXJ6eEh1azgwdXR3eFJ2WWY4ZUJMc3F2NDgvUDZON0VOWTBZUzdqVmlzQVZtVFBtU3E1M01rY2dDMzI1Q0E9PQo=".into()};
        update.verify(b"probe\r\n", key).unwrap();
        assert!(update.verify(b"other", key).is_err());
        update.version.patch += 1;
        assert!(update.verify(b"probe\r\n", key).is_err());
    }
}
