use crate::{Client, Content, Image, Secret, art_image};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

const DAY: Duration = Duration::from_secs(86400);
const IMAGE_LIMIT: u64 = 512 * 1024 * 1024;

pub fn directory(root: &Path, server: &str, user: &str, address: &str) -> PathBuf {
    let key = Sha256::digest(format!("{server}\0{user}\0{address}"));
    root.join("cache").join(format!("{key:x}"))
}

fn read(path: &Path, age: Duration) -> Option<Vec<u8>> {
    let meta = path.metadata().ok()?;
    if meta.len() > 32 * 1024 * 1024 || meta.modified().ok()?.elapsed().ok()? > age {
        return None;
    }
    fs::read(path).ok()
}

pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.persist(path)?;
    Ok(())
}

pub fn home(dir: &Path) -> Option<Content> {
    let bytes = read(&dir.join("home-v2"), DAY)?;
    let data: Secret = serde_json::from_slice(&bytes).ok()?;
    let content = Content {
        rows: serde_json::from_str(&data.0).ok()?,
        ..Default::default()
    };
    (!content.rows.is_empty()).then_some(content)
}

pub fn save_home(dir: &Path, content: &Content) {
    if let Ok(rows) = serde_json::to_string(&content.rows)
        && let Ok(bytes) = serde_json::to_vec(&Secret(rows))
    {
        let _ = write(&dir.join("home-v2"), &bytes);
    }
}

pub fn artwork_path(dir: &Path, url: &str) -> PathBuf {
    dir.join("images").join(format!("{:x}", Sha256::digest(url)))
}

pub fn artwork(dir: &Path, client: &Client, url: &str) -> Option<Arc<Image>> {
    static WRITES: AtomicUsize = AtomicUsize::new(0);
    let path = artwork_path(dir, url);
    let dir = dir.join("images");
    let age = if url.contains("tag=") {
        DAY * 30
    } else {
        Duration::from_secs(900)
    };
    if let Some(image) = read(&path, age).and_then(art_image) {
        return Some(image);
    }
    let image = art_image(client.fetch(url).ok()?)?;
    if write(&path, &image.bytes).is_ok() && WRITES.fetch_add(1, Ordering::Relaxed).is_multiple_of(64) {
        let mut size = 0;
        let mut files = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for file in entries.flatten() {
                if file.file_name().len() == 64
                    && let Ok(meta) = file.metadata()
                    && let Ok(time) = meta.modified()
                {
                    size += meta.len();
                    files.push((time, meta.len(), file.path()));
                }
            }
        }
        if size > IMAGE_LIMIT {
            files.sort_unstable();
            for (_, len, path) in files {
                if fs::remove_file(path).is_ok() {
                    size -= len;
                }
                if size < IMAGE_LIMIT * 9 / 10 {
                    break;
                }
            }
        }
    }
    Some(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_files_are_ignored_and_new_writes_replace_them() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("entry");
        write(&file, b"before").unwrap();
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - DAY * 2)
            .unwrap();
        assert!(read(&file, DAY).is_none());
        write(&file, b"after").unwrap();
        assert_eq!(read(&file, DAY).unwrap(), b"after");
    }

    #[test]
    fn snapshots_are_isolated_and_bad_data_is_a_miss() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = directory(tmp.path(), "server", "user", "url");
        let item = serde_json::from_str(r#"{"Id":"test","Name":"Movie","Type":"Movie"}"#).unwrap();
        save_home(
            &dir,
            &Content {
                rows: vec![("Latest".into(), vec![item])],
                ..Default::default()
            },
        );
        assert_eq!(home(&dir).unwrap().rows[0].1[0].id, "test");
        assert!(home(&directory(tmp.path(), "server", "other", "url")).is_none());
        assert!(home(&directory(tmp.path(), "other", "user", "url")).is_none());
        write(&dir.join("home-v2"), b"broken").unwrap();
        assert!(home(&dir).is_none());
    }
}
