mod pages;
mod text;

pub use pages::{Page, Pages};
pub use text::{Contents, Text};

use jfc_text::t;
use std::{fs::File, io::Read, path::Path};

pub enum Book {
    Pages(Pages),
    Text(Box<Text>),
}

pub fn can_read(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, extension)| {
        ["epub", "pdf", "cbz", "cbr", "cb7", "cbt"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

pub fn open(path: &Path) -> Result<Book, String> {
    let mut start = Vec::new();
    File::open(path)
        .and_then(|file| file.take(1024).read_to_end(&mut start))
        .map_err(|e| e.to_string())?;
    if start.windows(5).any(|bytes| bytes == b"%PDF-") {
        return Pages::pdf(path).map(Book::Pages);
    }
    if start.starts_with(b"PK") {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let mut archive = zip::ZipArchive::new(file).map_err(|_| t!("This book is damaged"))?;
        if archive.by_name("META-INF/container.xml").is_ok() {
            if ["META-INF/rights.xml", "META-INF/sinf.xml"]
                .iter()
                .any(|name| archive.by_name(name).is_ok())
            {
                return Err(t!("This book is protected with DRM").into());
            }
            return Text::open(path).map(Box::new).map(Book::Text);
        }
    }
    Pages::comic(path, &start).map(Book::Pages)
}

#[cfg(test)]
mod tests;
