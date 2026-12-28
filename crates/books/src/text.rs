use jfc_text::t;
use rbook::{
    Epub,
    epub::rewrite::{EpubRewriteOptions, PathRewrite},
};
use std::{collections::HashMap, path::Path};

pub struct Contents {
    pub label: String,
    pub depth: usize,
    pub block: usize,
}

pub struct Text {
    epub: Epub,
    blocks: Vec<Block>,
    places: HashMap<String, usize>,
    pub contents: Vec<Contents>,
}

struct Block {
    html: String,
    start: usize,
}

impl Text {
    pub(crate) fn open(path: &Path) -> Result<Self, String> {
        let epub = Epub::open(path).map_err(|e| t!("Could not open this book: %{error}", error = e))?;
        let rewrite = EpubRewriteOptions::new().rewrite_paths(PathRewrite::root_relative());
        let mut splitter = Splitter::default();
        for entry in epub.spine().iter().filter(|entry| entry.is_linear()) {
            if let Some(entry) = entry.manifest_entry()
                && let Ok(source) = entry.read_str_with(&rewrite)
            {
                splitter.add(entry.href().path().as_str(), &source);
            }
        }
        let Splitter { blocks, places, .. } = splitter;
        if blocks.is_empty() {
            return Err(t!("This book has no pages").into());
        }
        let mut contents = Vec::new();
        if let Some(root) = epub.toc().contents() {
            for entry in root.flatten() {
                let Some(href) = entry.href() else { continue };
                if let Some(block) = find(&places, href.as_str()) {
                    contents.push(Contents {
                        label: entry.label().trim().to_owned(),
                        depth: entry.depth().saturating_sub(1),
                        block,
                    });
                }
            }
        }
        Ok(Self {
            epub,
            blocks,
            places,
            contents,
        })
    }

    pub fn count(&self) -> usize {
        self.blocks.len()
    }

    pub fn block(&self, index: usize) -> &str {
        &self.blocks[index].html
    }

    pub fn resource(&self, path: &str) -> Option<Vec<u8>> {
        self.epub.manifest().by_href(path)?.read_bytes().ok()
    }

    pub fn link(&self, href: &str) -> Option<usize> {
        find(&self.places, href)
    }

    pub fn progress(&self, block: usize, part: f32) -> f64 {
        let start = self.blocks[block].start as f64;
        let end = self.blocks.get(block + 1).map_or(self.length(), |next| next.start) as f64;
        (start + (end - start) * f64::from(part)) / self.length() as f64
    }

    pub fn position(&self, progress: f64) -> (usize, f32) {
        let at = progress.clamp(0., 1.) * self.length() as f64;
        let block = self.blocks.partition_point(|block| block.start as f64 <= at) - 1;
        let start = self.blocks[block].start as f64;
        let end = self.blocks.get(block + 1).map_or(self.length(), |next| next.start) as f64;
        (block, ((at - start) / (end - start)) as f32)
    }

    fn length(&self) -> usize {
        self.blocks.last().map_or(0, |block| block.start + weight(&block.html))
    }
}

fn find(places: &HashMap<String, usize>, href: &str) -> Option<usize> {
    let path = href.split('#').next()?;
    places.get(href).or_else(|| places.get(path)).copied()
}

fn weight(html: &str) -> usize {
    let mut inside = false;
    let letters = html.chars().filter(|c| {
        inside = *c == '<' || inside && *c != '>';
        !inside && *c != '>'
    });
    letters.count().max(1)
}

const WRAPPERS: [&str; 8] = ["body", "div", "section", "article", "main", "header", "footer", "aside"];
const EMPTY: [&str; 9] = ["br", "hr", "img", "image", "wbr", "col", "input", "source", "link"];
const INLINE: [&str; 22] = [
    "a", "abbr", "b", "bdi", "bdo", "big", "cite", "code", "del", "dfn", "em", "font", "i", "ins", "mark", "q", "s",
    "small", "span", "strong", "sub", "sup",
];

#[derive(Default)]
struct Splitter {
    blocks: Vec<Block>,
    places: HashMap<String, usize>,
    current: String,
    length: usize,
}

impl Splitter {
    fn add(&mut self, path: &str, source: &str) {
        let mut rest = &source[source.find("<body").unwrap_or(0)..];
        let mut open: Vec<&str> = Vec::new();
        self.places.insert(path.to_owned(), self.blocks.len());
        while let Some(start) = rest.find('<') {
            self.current.push_str(&rest[..start]);
            rest = &rest[start..];
            if rest.starts_with("<!--") {
                rest = rest.find("-->").map_or("", |end| &rest[end + 3..]);
                continue;
            }
            let mut quote = None;
            let end = rest.find(|c| {
                match quote {
                    Some(mark) if c == mark => quote = None,
                    None if c == '"' || c == '\'' => quote = Some(c),
                    None => return c == '>',
                    _ => {}
                }
                false
            });
            let Some(end) = end else { break };
            let tag = &rest[1..end];
            rest = &rest[end + 1..];
            let closing = tag.starts_with('/');
            let tag = tag.trim_start_matches('/');
            let name = tag
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .unwrap_or_default();
            let attributes = tag[name.len()..].trim_end_matches('/').trim_end();
            let name = name.rsplit(':').next().unwrap_or_default();
            if name == "svg" {
                continue;
            }
            let outside = open.iter().all(|name| WRAPPERS.contains(name));
            if closing {
                let Some(at) = open.iter().rposition(|open| *open == name) else {
                    continue;
                };
                open.truncate(at);
                let outside_now = open.iter().all(|name| WRAPPERS.contains(name));
                if outside && WRAPPERS.contains(&name) {
                    self.finish();
                } else {
                    self.current.push_str(&format!("</{name}>"));
                    if outside_now && !INLINE.contains(&name) {
                        self.finish();
                    }
                }
                continue;
            }
            let wrapper = outside && WRAPPERS.contains(&name);
            if wrapper || outside && !INLINE.contains(&name) && name != "br" {
                self.finish();
            }
            for key in [" id=", " name="] {
                if let Some((_, value)) = attributes.split_once(key)
                    && let Some(mark) = value.chars().next()
                    && let Some(id) = value[1..].split(mark).next()
                {
                    self.places.insert(format!("{path}#{id}"), self.blocks.len());
                }
            }
            if !wrapper {
                let (name, attributes) = match name {
                    "image" => (
                        "img",
                        attributes.replace("xlink:href=", "src=").replace(" href=", " src="),
                    ),
                    "a" => (name, attributes.replace("href=\"#", &format!("href=\"{path}#"))),
                    _ => (name, attributes.to_owned()),
                };
                self.current.push_str(&format!("<{name}{attributes}>"));
            }
            if EMPTY.contains(&name) {
                if outside && matches!(name, "hr" | "img" | "image") {
                    self.finish();
                }
            } else if !tag.ends_with('/') {
                open.push(name);
            } else if !wrapper {
                self.current.push_str(&format!("</{name}>"));
            }
        }
        self.finish();
    }

    fn finish(&mut self) {
        let html = std::mem::take(&mut self.current);
        if weight(html.trim()) > 1 || html.contains("<img") || html.contains("<hr") {
            let length = weight(&html);
            self.blocks.push(Block {
                html,
                start: self.length,
            });
            self.length += length;
        }
    }
}
