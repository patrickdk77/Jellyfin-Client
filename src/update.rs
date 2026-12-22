use base64::{Engine, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use std::{
    error::Error,
    fs,
    io::{Read, Write},
    os::windows::fs::OpenOptionsExt,
    process::Command,
    time::Duration,
};

pub struct Installer {
    _lock: fs::File,
    path: tempfile::TempPath,
}

const RELEASES: &str = "https://github.com/thororen1234/Jellyfin-Client/releases";
pub const KEY: Option<&str> = option_env!("JFC_UPDATE_PUBLIC_KEY");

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
        let data = agent()
            .get(format!("{RELEASES}/latest/download/latest.json"))
            .call()?
            .body_mut()
            .with_config()
            .limit(64 * 1024)
            .read_to_vec()?;
        let update = Self::parse(&data)?;
        Ok((update.version > Version::parse(env!("CARGO_PKG_VERSION"))?).then_some(update))
    }

    fn parse(data: &[u8]) -> Result<Self, Box<dyn Error>> {
        let manifest: serde_json::Value = serde_json::from_slice(data)?;
        let version = Version::parse(manifest["version"].as_str().ok_or("Missing version")?)?;
        let platform = &manifest["platforms"]["windows-x86_64"];
        let url = format!("{RELEASES}/download/v{version}/Jellyfin-Client-{version}-x64-setup.exe");
        if platform["url"] != url || !version.pre.is_empty() || !version.build.is_empty() {
            return Err("Invalid Windows release".into());
        }
        Ok(Self {
            version,
            url,
            signature: platform["signature"].as_str().ok_or("Missing signature")?.into(),
        })
    }

    fn verify(&self, bytes: &[u8], key: &str) -> Result<(), Box<dyn Error>> {
        let public = PublicKey::decode(&String::from_utf8(STANDARD.decode(key.trim())?)?)?;
        let signature = Signature::decode(&String::from_utf8(STANDARD.decode(self.signature.trim())?)?)?;
        public.verify(bytes, &signature, false)?;
        if signature.trusted_comment().split('\t').next_back() != Some(format!("version:{}", self.version).as_str()) {
            return Err("Installer version does not match the release".into());
        }
        Ok(())
    }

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
        self.verify(&bytes, KEY.ok_or("Missing update key")?)?;
        Ok(Installer { _lock: lock, path })
    }
}

impl Installer {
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
    #[ignore = "requires a signed Windows installer"]
    fn signed_release() {
        let dir = std::env::var("JFC_VERIFY_RELEASE").unwrap();
        let dir = std::path::Path::new(&dir);
        let update = Update::parse(&fs::read(dir.join("latest.json")).unwrap()).unwrap();
        assert_eq!(update.version.to_string(), env!("CARGO_PKG_VERSION"));
        let mut bytes = fs::read(dir.join(update.url.rsplit('/').next().unwrap())).unwrap();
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
