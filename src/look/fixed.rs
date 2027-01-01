//! The colors that are the same with every theme, each with its reason. A test looks for all others, which have to be a
//! part or a color of the palette.

/// A file and its colors as they are written there. The comment says why no theme changes them.
const FIXED: &[(&str, &[&str])] = &[
    // The round buttons on the picture of a title.
    ("downloads/desktop.rs", &["rgba(0x0c1017aa)"]),
    // A drawing.
    (
        "egg.rs",
        &[
            "rgb(0x0b3f6b)",
            "rgb(0x020817)",
            "rgb(0x1d1c1a)",
            "rgba(0x1d1c1a50)",
            "rgb(0xa9a69e)",
        ],
    ),
    // Darkens the page behind a dialog.
    ("media.rs", &["rgba(0x00000099)"]),
    // Signs on a photo.
    ("photos.rs", &["rgba(0x090b10cc)", "rgba(0xffffff30)"]),
    // The star of a favorite.
    ("photos.rs", &["rgb(0xffcf57)"]),
    // Signs and words on a video.
    ("player.rs", &["rgb(0x090b10)", "rgb(0xffffff)", "rgba(0x00000001)"]),
    // Darkens the video behind a dialog.
    ("player.rs", &["rgba(0x00000099)"]),
    // Darkens the page behind a dialog.
    ("plugins.rs", &["rgba(0x000000a0)"]),
    // The paper of a book, Sepia.
    ("reader.rs", &["rgb(0xf4ecd8)", "rgb(0x3b2f20)", "rgb(0x005a9e)"]),
    // The paper of a book, Light.
    ("reader.rs", &["rgb(0xffffff)", "rgb(0x1a1a1a)", "rgb(0x005a9e)"]),
    // The paper of a book, Dark.
    ("reader.rs", &["rgb(0x101010)", "rgb(0xd8d8d8)", "rgb(0x6cb8ff)"]),
    // Signs on the page of a comic.
    (
        "reader.rs",
        &["rgba(0x090b10cc)", "rgba(0xffffff30)", "rgba(0x80808050)"],
    ),
    // Pictures on the whole screen.
    ("screensaver.rs", &["rgb(0x101319)", "rgba(0x00000099)"]),
    // The shade below words on a picture.
    ("screensaver.rs", &["rgba(0x00000000)", "rgba(0x000000b3)"]),
    // The groove and the dot on the picture of a title.
    ("tv/card.rs", &["rgba(0xffffff59)", "rgba(0x000000a0)"]),
    // What is below the words on a video or a photo.
    ("tv/mod.rs", &["rgb(0x101010)"]),
    // Darkens the page behind a menu or a list.
    ("tv/mod.rs", &["rgba(0x00000073)"]),
    // Words and buttons on a photo.
    ("tv/photos.rs", &["rgba(0x181818eb)", "rgba(0x3c3c3ccc)"]),
    // Darkens the photo behind a list.
    ("tv/photos.rs", &["rgba(0x00000080)"]),
    // The marks and the names of chapters on a video.
    ("tv/player.rs", &["rgb(0x101010)", "rgba(0x090b10ee)"]),
    // Darkens the video behind a question.
    ("tv/player.rs", &["rgba(0x000000a6)"]),
    // Words and buttons on the page of a comic.
    ("tv/reader.rs", &["rgba(0x181818eb)", "rgba(0x3c3c3ccc)"]),
    // Darkens the book behind a list.
    ("tv/reader.rs", &["rgba(0x00000080)"]),
    // The groove of the progress on the paper of a book.
    ("tv/reader.rs", &["rgba(0x80808066)"]),
    // Deletes something.
    ("ui.rs", &["rgb(0x8f2d2d)", "rgb(0xa83a3a)"]),
    // The star of a favorite.
    ("ui.rs", &["rgb(0xffcf57)"]),
    // Signs on the picture of a title.
    ("ui.rs", &["rgba(0x0c1017aa)", "rgba(0x101010dc)", "rgba(0x101010df)"]),
];

/// Files or folders whose colors are not checked.
const OPEN: [&str; 0] = [];

/// This file, which names them.
const HERE: &str = "look/fixed.rs";

/// The colors written into a source file, without its tests. A call counts if there is a number anywhere in it.
fn colors(source: &str) -> Vec<&str> {
    let code = source.split("\n#[cfg(test)]\nmod ").next().unwrap_or_default();
    let starts = code
        .match_indices("rgb")
        .filter(|(at, _)| !code[..*at].ends_with(|letter: char| letter.is_alphanumeric() || letter == '_'));
    let calls = starts.filter_map(|(at, _)| {
        let call = &code[at..];
        call.find('(').filter(|open| matches!(&call[..*open], "rgb" | "rgba"))?;
        let mut open = 0;
        let end = call.find(|letter| {
            open += i32::from(letter == '(') - i32::from(letter == ')');
            letter == ')' && open == 0
        })?;
        Some(&call[..=end]).filter(|call| call.contains("0x"))
    });
    calls.collect()
}

/// Every source file below a folder.
fn sources(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let entries = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    let files = entries.flat_map(|path| if path.is_dir() { sources(&path) } else { vec![path] });
    files
        .filter(|path| path.extension().is_some_and(|kind| kind == "rs"))
        .collect()
}

#[test]
fn every_color_follows_the_theme_or_has_a_reason() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut unknown = Vec::new();
    let mut used = std::collections::HashSet::new();
    for path in sources(&src) {
        let name = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        if name == HERE || OPEN.iter().any(|folder| name.starts_with(folder)) {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        for color in colors(&source) {
            let known = FIXED
                .iter()
                .find(|(file, colors)| *file == name && colors.contains(&color));
            match known {
                Some(_) => _ = used.insert((name.clone(), color.to_owned())),
                None => unknown.push(format!("{name}: {color}")),
            }
        }
    }
    assert!(
        unknown.is_empty(),
        "Take a part or a color of the palette, or write it into FIXED with the reason: {unknown:#?}"
    );
    let listed = FIXED
        .iter()
        .flat_map(|(file, colors)| colors.iter().map(move |color| (*file, *color)));
    let old: Vec<_> = listed
        .filter(|(file, color)| !used.contains(&(file.to_string(), color.to_string())))
        .collect();
    assert!(old.is_empty(), "These are not in the code any more: {old:?}");
}

#[test]
fn finds_the_colors_of_a_file() {
    let source = "a.bg(rgb(0x101010)).text(rgba(if on { 0xffffff80 } else { f(1) })); let x = rgb(own); my_rgb(0x1); \
        \n#[cfg(test)]\nmod tests { rgb(0x202020) }";
    assert_eq!(
        colors(source),
        ["rgb(0x101010)", "rgba(if on { 0xffffff80 } else { f(1) })"]
    );
}
