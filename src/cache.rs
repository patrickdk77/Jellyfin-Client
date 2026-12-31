use crate::{Client, Content, Image, Page, Secret, art_image, is_tv, photos};
use jfc_core::news::Words;
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::HashMap,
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
const PAGE_LIMIT: u64 = 32 * 1024 * 1024;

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

/// The lists that are shown from the disk at once, while the server is asked for them again.
pub fn keeps(page: &Page) -> bool {
    matches!(
        page,
        Page::Home | Page::Libraries | Page::Library(..) | Page::Favorites | Page::Playlists
    )
}

fn page_path(dir: &Path, page: &Page, offset: usize) -> PathBuf {
    match page {
        Page::Home => dir.join("home-v2"),
        page => dir
            .join("pages")
            .join(format!("{:x}", Sha256::digest(format!("{page:?} {offset}")))),
    }
}

pub fn page(dir: &Path, page: &Page, offset: usize) -> Option<Content> {
    if !keeps(page) {
        return None;
    }
    let age = if *page == Page::Home { DAY } else { DAY * 30 };
    let data: Secret = serde_json::from_slice(&read(&page_path(dir, page, offset), age)?).ok()?;
    let mut content = Content::default();
    if *page == Page::Home {
        content.rows = serde_json::from_str(&data.0).ok()?;
        content.news = news(dir).unwrap_or_default();
    } else {
        // An older version of the app has not written the last two.
        let old = |_| serde_json::from_str(&data.0).map(|(rows, total, more)| (rows, total, more, None, false));
        let (rows, total, more, albums, has_photos) = serde_json::from_str(&data.0).or_else(old).ok()?;
        content = Content {
            rows,
            total,
            more,
            albums,
            has_photos,
            ..content
        };
    }
    let (_, items) = content.rows.first()?;
    if let Page::Library(_, _, options) = page
        && options.may_have_photos()
        && is_tv()
        && content.albums.is_none()
    {
        content.albums = photos::albums_in(items);
    }
    Some(content)
}

pub fn save_page(dir: &Path, page: &Page, offset: usize, content: &Content) {
    if !keeps(page) {
        return;
    }
    let mut content = Cow::Borrowed(content);
    if !content.lost.is_empty()
        && let Some(old) = self::page(dir, page, offset)
    {
        content.to_mut().keep_lost(&old);
    }
    let data = if *page == Page::Home {
        serde_json::to_string(&content.rows)
    } else {
        let page = &*content;
        serde_json::to_string(&(&page.rows, page.total, page.more, page.albums, page.has_photos))
    };
    if let Ok(data) = data
        && let Ok(bytes) = serde_json::to_vec(&Secret(data))
        && write(&page_path(dir, page, offset), &bytes).is_ok()
        && *page != Page::Home
    {
        prune(&dir.join("pages"), PAGE_LIMIT);
    }
}

/// The words below the shows of Home.
fn news(dir: &Path) -> Option<HashMap<String, Words>> {
    let data: Secret = serde_json::from_slice(&read(&dir.join("home-news"), DAY)?).ok()?;
    serde_json::from_str(&data.0).ok()
}

pub fn save_news(dir: &Path, news: &HashMap<String, Words>) {
    if let Ok(data) = serde_json::to_string(news)
        && let Ok(bytes) = serde_json::to_vec(&Secret(data))
    {
        let _ = write(&dir.join("home-news"), &bytes);
    }
}

/// Deletes the oldest files until the folder is well below the limit.
fn prune(dir: &Path, limit: u64) {
    let mut size = 0;
    let mut files = Vec::new();
    for file in fs::read_dir(dir).into_iter().flatten().flatten() {
        if file.file_name().len() == 64
            && let Ok(meta) = file.metadata()
            && let Ok(time) = meta.modified()
        {
            size += meta.len();
            files.push((time, meta.len(), file.path()));
        }
    }
    if size > limit {
        files.sort_unstable();
        for (_, len, path) in files {
            if fs::remove_file(path).is_ok() {
                size -= len;
            }
            if size < limit * 9 / 10 {
                break;
            }
        }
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
        prune(&dir, IMAGE_LIMIT);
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
        save_page(
            &dir,
            &Page::Home,
            0,
            &Content {
                rows: vec![("Latest".into(), vec![item])],
                ..Default::default()
            },
        );
        let shown = page(&dir, &Page::Home, 0).unwrap();
        assert_eq!((shown.rows[0].1[0].id.as_str(), shown.news.len()), ("test", 0));
        let words = Words {
            new: Some(jfc_core::news::New::Count(3)),
            next: None,
        };
        save_news(&dir, &HashMap::from([("show".into(), words)]));
        assert!(page(&dir, &Page::Home, 0).unwrap().news["show"].new.is_some());
        assert!(page(&directory(tmp.path(), "server", "other", "url"), &Page::Home, 0).is_none());
        assert!(page(&directory(tmp.path(), "other", "user", "url"), &Page::Home, 0).is_none());
        write(&dir.join("home-v2"), b"broken").unwrap();
        assert!(page(&dir, &Page::Home, 0).is_none());
    }

    #[test]
    fn a_row_that_the_server_did_not_send_stays_on_the_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let row = |name: &str, id: &str| {
            let item = serde_json::from_value(serde_json::json!({"Id": id})).unwrap();
            (name.to_owned(), vec![item])
        };
        let mut content = Content {
            rows: vec![row("My Media", "a"), row("Next Up", "b"), row("Latest", "c")],
            ..Default::default()
        };
        save_page(tmp.path(), &Page::Home, 0, &content);
        content.rows = vec![row("My Media", "a2"), row("Latest", "c2")];
        content.lose("Next Up", false);
        save_page(tmp.path(), &Page::Home, 0, &content);
        let ids = || {
            let rows = page(tmp.path(), &Page::Home, 0).unwrap().rows;
            rows.iter().map(|(_, items)| items[0].id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(ids(), ["a2", "b", "c2"]);
        // It is empty now.
        content.lost.clear();
        save_page(tmp.path(), &Page::Home, 0, &content);
        assert_eq!(ids(), ["a2", "c2"]);
    }

    #[test]
    fn every_view_of_a_library_has_its_own_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let library = |sort| {
            let options = crate::browse::LibraryOptions {
                sort,
                ..Default::default()
            };
            Page::Library("movies".into(), "Movies".into(), options)
        };
        let item = serde_json::from_str(r#"{"Id":"test","Name":"Movie","Type":"Movie"}"#).unwrap();
        let content = Content {
            rows: vec![("Movies".into(), vec![item])],
            total: 250,
            more: true,
            ..Default::default()
        };
        save_page(tmp.path(), &library(0), 100, &content);
        let shown = page(tmp.path(), &library(0), 100).unwrap();
        assert_eq!(
            (shown.rows[0].1[0].id.as_str(), shown.total, shown.more),
            ("test", 250, true)
        );
        assert!(page(tmp.path(), &library(0), 0).is_none());
        assert!(page(tmp.path(), &library(1), 100).is_none());
        save_page(tmp.path(), &Page::Search("a".into()), 0, &content);
        assert!(page(tmp.path(), &Page::Search("a".into()), 0).is_none());
    }

    #[test]
    fn a_library_keeps_on_the_disk_that_it_has_photos() {
        let tmp = tempfile::tempdir().unwrap();
        let options = crate::browse::LibraryOptions {
            kind: "homevideos".into(),
            ..Default::default()
        };
        let library = Page::Library("home".into(), "Home".into(), options);
        let video = serde_json::from_str(r#"{"Id":"test","Name":"Video","Type":"Video"}"#).unwrap();
        let content = Content {
            rows: vec![("Home".into(), vec![video])],
            total: 250,
            more: true,
            albums: Some(3),
            has_photos: true,
            ..Default::default()
        };
        save_page(tmp.path(), &library, 0, &content);
        let read = || {
            let shown = page(tmp.path(), &library, 0).unwrap();
            (shown.total, shown.more, shown.albums, shown.has_photos)
        };
        assert_eq!(read(), (250, true, Some(3), true));
        // What a version without these two has written.
        let old = Secret(serde_json::to_string(&(&content.rows, content.total, content.more)).unwrap());
        write(&page_path(tmp.path(), &library, 0), &serde_json::to_vec(&old).unwrap()).unwrap();
        assert_eq!(read(), (250, true, None, false));
    }

    #[test]
    fn the_oldest_pages_are_deleted_first() {
        let tmp = tempfile::tempdir().unwrap();
        let now = std::time::SystemTime::now();
        let path = |n: u8| tmp.path().join(format!("{n:064x}"));
        for n in 0..10 {
            write(&path(n), &[0; 100]).unwrap();
            let file = fs::File::options().write(true).open(path(n)).unwrap();
            file.set_modified(now - Duration::from_secs(u64::from(100 - n)))
                .unwrap();
        }
        prune(tmp.path(), 1000);
        assert!(path(0).exists());
        prune(tmp.path(), 500);
        assert_eq!((0..10).filter(|n| path(*n).exists()).collect::<Vec<_>>(), [6, 7, 8, 9]);
    }
}
