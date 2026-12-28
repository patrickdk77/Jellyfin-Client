use super::*;
use std::io::{Cursor, Write};

const NAMES: [&str; 5] = [
    "Book/page 10.bmp",
    "Book/page 2.bmp",
    "Book/page 1.bmp",
    "Book/notes.txt",
    "ComicInfo.xml",
];

fn files() -> [(&'static str, Vec<u8>); 5] {
    NAMES.map(|name| {
        let shade = match name {
            "Book/page 1.bmp" => 1,
            "Book/page 2.bmp" => 2,
            "Book/page 10.bmp" => 10,
            _ => return (name, b"<Manga>YesAndRightToLeft</Manga>".to_vec()),
        };
        let mut data = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(40, 80, image::Rgb([shade, 0, 200]))
            .write_to(&mut data, image::ImageFormat::Bmp)
            .unwrap();
        (name, data.into_inner())
    })
}

fn check_comic(data: &[u8]) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book");
    std::fs::write(&path, data).unwrap();
    let Ok(Book::Pages(pages)) = open(&path) else {
        panic!("not a comic")
    };
    assert!(pages.right_to_left && pages.are_upright());
    assert_eq!(pages.count(), 3);
    for (index, shade) in [1, 2, 10].into_iter().enumerate() {
        let page = pages.page(index, 40, 40).unwrap();
        assert_eq!((page.width, page.height), (20, 40));
        assert_eq!(page.bgra[..4], [200, 0, shade, 255]);
    }
    assert!(pages.page(3, 40, 40).is_none());
}

fn zip(files: &[(&str, impl AsRef<[u8]>)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in files {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(text.as_ref()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn comics_from_every_archive() {
    check_comic(&zip(&files()));

    let mut tar = tar::Builder::new(Vec::new());
    for (name, data) in files() {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_cksum();
        tar.append_data(&mut header, name, data.as_slice()).unwrap();
    }
    check_comic(&tar.into_inner().unwrap());

    let mut seven = sevenz_rust2::ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    for (name, data) in files() {
        seven
            .push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(data.as_slice()))
            .unwrap();
    }
    check_comic(&seven.finish().unwrap().into_inner());

    for version in [rars::ArchiveVersion::Rar40, rars::ArchiveVersion::Rar50] {
        let mut rar = rars::builder::Builder::new(version).solid(true);
        for (name, data) in files() {
            rar.add_bytes(name.into(), data, None, None).unwrap();
        }
        let mut data = Vec::new();
        rar.write_to(&mut data, &Default::default(), None).unwrap();
        check_comic(&data);
    }
}

#[test]
fn pages_sort_by_number() {
    let mut names = ["b1.jpg", "a10.jpg", "A2.jpg", "a002b.jpg", "a.jpg"];
    names.sort_by(|a, b| pages::by_name(a, b));
    assert_eq!(names, ["a.jpg", "A2.jpg", "a002b.jpg", "a10.jpg", "b1.jpg"]);
}

#[test]
fn damaged_books_say_so() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book");
    for data in [
        &b"PK\x03\x04junk"[..],
        b"Rar!\x1a\x07\x00junk",
        b"%PDF-1.4 junk",
        b"junk",
        b"",
    ] {
        std::fs::write(&path, data).unwrap();
        assert!(open(&path).is_err());
    }
}

#[test]
fn pdf_pages_are_drawn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book");
    let pdf = "%PDF-1.4\n\
        1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj\n\
        2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj\n\
        3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 100 200]/Contents 4 0 R>> endobj\n\
        4 0 obj <</Length 29>> stream\n1 0 0 rg 0 0 100 200 re f    \nendstream endobj\n\
        trailer <</Root 1 0 R>>";
    let pages = |pdf: String| {
        std::fs::write(&path, pdf).unwrap();
        let Ok(Book::Pages(pages)) = open(&path) else {
            panic!("not a PDF")
        };
        pages
    };
    assert!(!pages(pdf.replace("100 200]", "300 200]")).are_upright());
    let pages = pages(pdf.to_owned());
    assert!(pages.are_upright());
    assert_eq!(pages.count(), 1);
    let page = pages.page(0, 1000, 400).unwrap();
    assert_eq!((page.width, page.height), (200, 400));
    assert_eq!(page.bgra[..4], [0, 0, 255, 255]);
}

#[test]
fn epub_text_contents_and_position() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book");
    let book = zip(&[
        ("mimetype", "application/epub+zip"),
        (
            "META-INF/container.xml",
            r#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        ),
        (
            "OEBPS/book.opf",
            r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">x</dc:identifier><dc:title>Book</dc:title><dc:language>en</dc:language></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="cover" href="text/cover.xhtml" media-type="application/xhtml+xml"/><item id="one" href="text/one.xhtml" media-type="application/xhtml+xml"/><item id="art" href="art/a%20b.png" media-type="image/png"/></manifest><spine><itemref idref="cover"/><itemref idref="one"/></spine></package>"#,
        ),
        (
            "OEBPS/nav.xhtml",
            r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol><li><a href="text/one.xhtml">One</a><ol><li><a href="text/one.xhtml#later">Later</a></li></ol></li></ol></nav></body></html>"#,
        ),
        (
            "OEBPS/text/cover.xhtml",
            r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><image xlink:href="../art/a%20b.png"/></svg></body></html>"#,
        ),
        (
            "OEBPS/text/one.xhtml",
            r##"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>No</title></head><body><div class="c"><h1>One</h1><p>First <i>part</i>.<br/>Next</p><p/><ul><li>a</li><li>b</li></ul></div><!-- no --><p id="later">Later, <a href="#later">here</a></p></body></html>"##,
        ),
        ("OEBPS/art/a b.png", "art"),
    ]);
    std::fs::write(&path, book).unwrap();
    let Ok(Book::Text(text)) = open(&path) else {
        panic!("not an EPUB")
    };
    let blocks: Vec<_> = (0..text.count()).map(|index| text.block(index).trim()).collect();
    assert_eq!(
        blocks,
        [
            r#"<img src="/OEBPS/art/a%20b.png">"#,
            "<h1>One</h1>",
            "<p>First <i>part</i>.<br>Next</p>",
            "<ul><li>a</li><li>b</li></ul>",
            r#"<p id="later">Later, <a href="/OEBPS/text/one.xhtml#later">here</a></p>"#,
        ]
    );
    assert_eq!(text.resource("/OEBPS/art/a%20b.png").unwrap(), b"art");
    let contents: Vec<_> = text
        .contents
        .iter()
        .map(|entry| (entry.label.as_str(), entry.depth, entry.block))
        .collect();
    assert_eq!(contents, [("One", 0, 1), ("Later", 1, 4)]);
    assert_eq!(text.link("/OEBPS/text/one.xhtml#later"), Some(4));
    for (block, part) in [(0, 0.), (2, 0.5), (4, 0.25)] {
        let (found, at) = text.position(text.progress(block, part));
        assert_eq!(found, block);
        assert!((at - part).abs() < 0.01);
    }
    assert_eq!(text.position(1.).0, 4);
}
