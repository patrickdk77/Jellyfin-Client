use cssparser::{ParseError, Parser, ParserInput, Token};
use jfc_text::t;
use url::Url;

pub const MAX_CSS_BYTES: usize = 2 << 20;
const MAX_TOTAL_BYTES: usize = 16 << 20;
const MAX_SHEETS: usize = 128;
const MAX_IMPORT_DEPTH: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    Theme(String),
    QuickCss,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sheet {
    pub css: String,
    pub base_url: Option<String>,
    pub origin: Origin,
}

impl Sheet {
    /// Every address in it, also of what is not shown at the moment.
    pub(super) fn links(&self) -> impl Iterator<Item = String> {
        let base = self.base_url.as_deref().and_then(|base| Url::parse(base).ok());
        let links = self.css.split("url(").skip(1).filter_map(|rest| rest.split(')').next());
        links.filter_map(move |link| {
            let link = link.trim().trim_matches(['"', '\'']);
            base.as_ref()?.join(link).ok().map(String::from)
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FontFace {
    pub family: String,
    pub weight: String,
    pub style: String,
    pub unicode_range: Option<String>,
    pub sources: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct Import {
    url: String,
    wrappers: Vec<String>,
}

pub fn normalize_link(link: &str) -> Option<String> {
    let mut url = Url::parse(link.trim()).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    url.set_fragment(None);
    if matches!(url.host_str(), Some("github.com" | "www.github.com")) {
        let path = url.path().trim_start_matches('/').to_owned();
        let parts: Vec<_> = path.splitn(4, '/').collect();
        if let [owner, repository, "blob" | "raw", rest] = parts[..] {
            let raw = format!("https://raw.githubusercontent.com/{owner}/{repository}/{rest}");
            return Url::parse(&raw).ok().map(String::from);
        }
    }
    Some(url.into())
}

fn split_imports(css: &str) -> (Vec<Import>, String) {
    let mut imports = Vec::new();
    let mut rest = String::with_capacity(css.len());
    let mut input = ParserInput::new(css);
    let mut parser = Parser::new(&mut input);
    let mut kept = 0;
    loop {
        parser.skip_whitespace();
        let start = parser.position().byte_index();
        let Ok(Token::AtKeyword(name)) = parser.next().cloned() else {
            break;
        };
        let name = name.to_ascii_lowercase();
        if !matches!(name.as_str(), "import" | "charset" | "layer") {
            break;
        }
        let statement = parser.parse_until_after(cssparser::Delimiter::Semicolon, |i| {
            let url = match i.next()?.clone() {
                Token::UnquotedUrl(url) | Token::QuotedString(url) => url.to_string(),
                Token::Function(name) if name.eq_ignore_ascii_case("url") => {
                    i.parse_nested_block(|i| Ok::<_, ParseError<()>>(i.expect_string()?.to_string()))?
                }
                _ => String::new(),
            };
            let mut wrappers = Vec::new();
            i.skip_whitespace();
            let mut condition = i.position();
            loop {
                let state = i.state();
                match i.next().cloned() {
                    Ok(Token::Ident(word)) if word.eq_ignore_ascii_case("layer") => {
                        wrappers.push("@layer".to_owned());
                    }
                    Ok(Token::Function(word))
                        if word.eq_ignore_ascii_case("layer") || word.eq_ignore_ascii_case("supports") =>
                    {
                        let inner = i.parse_nested_block(|i| {
                            let start = i.position();
                            while i.next().is_ok() {}
                            Ok::<_, ParseError<()>>(i.slice_from(start).trim().to_owned())
                        })?;
                        let is_layer = word.eq_ignore_ascii_case("layer");
                        wrappers.push(if is_layer {
                            format!("@layer {inner}")
                        } else {
                            format!("@supports ({inner})")
                        });
                    }
                    _ => {
                        i.reset(&state);
                        break;
                    }
                }
                i.skip_whitespace();
                condition = i.position();
            }
            while i.next().is_ok() {}
            let media = i.slice_from(condition).trim();
            if !media.is_empty() && !media.eq_ignore_ascii_case("all") {
                wrappers.push(format!("@media {media}"));
            }
            Ok::<_, ParseError<()>>(Import { url, wrappers })
        });
        let end = parser.position().byte_index();
        if css[start..end].contains('{') && name == "layer" {
            break;
        }
        if name == "import" {
            rest.push_str(&css[kept..start]);
            kept = end;
            imports.extend(statement.ok().filter(|import| !import.url.is_empty()));
        }
    }
    rest.push_str(&css[kept..]);
    (imports, rest)
}

fn font_faces(css: &str, base: &Url) -> Vec<FontFace> {
    let mut faces = Vec::new();
    if !css.to_ascii_lowercase().contains("@font-face") {
        return faces;
    }
    let mut input = ParserInput::new(css);
    let mut parser = Parser::new(&mut input);
    let mut in_rule = false;
    while let Ok(token) = parser.next().cloned() {
        match token {
            Token::AtKeyword(name) => in_rule = name.eq_ignore_ascii_case("font-face"),
            Token::CurlyBracketBlock if in_rule => {
                in_rule = false;
                let mut face = FontFace {
                    family: String::new(),
                    weight: "400".to_owned(),
                    style: "normal".to_owned(),
                    unicode_range: None,
                    sources: Vec::new(),
                };
                let _ = parser.parse_nested_block(|block| {
                    while !block.is_exhausted() {
                        let _ = block.parse_until_after(cssparser::Delimiter::Semicolon, |i| {
                            let name = i.expect_ident_cloned()?.to_ascii_lowercase();
                            i.expect_colon()?;
                            i.skip_whitespace();
                            if name == "src" {
                                face.sources = font_sources(i, base);
                                return Ok(());
                            }
                            let start = i.position();
                            while i.next().is_ok() {}
                            let value = i.slice_from(start).trim().trim_matches(['"', '\'']).to_owned();
                            match name.as_str() {
                                "font-family" => face.family = value,
                                "font-weight" => face.weight = value,
                                "font-style" => face.style = value,
                                "unicode-range" => face.unicode_range = Some(value),
                                _ => {}
                            }
                            Ok::<_, ParseError<()>>(())
                        });
                    }
                    Ok::<_, ParseError<()>>(())
                });
                if !face.family.is_empty() && !face.sources.is_empty() {
                    faces.push(face);
                }
            }
            _ => {}
        }
    }
    faces
}

fn font_sources(input: &mut Parser, base: &Url) -> Vec<String> {
    let mut sources: Vec<(String, String)> = Vec::new();
    while let Ok(token) = input.next().cloned() {
        let link = match token {
            Token::UnquotedUrl(link) => link.to_string(),
            Token::Function(name) => {
                let text = input.parse_nested_block(|i| {
                    let text = i.expect_ident_or_string()?.to_string();
                    Ok::<_, ParseError<()>>(text)
                });
                match (name.to_ascii_lowercase().as_str(), text) {
                    ("url", Ok(link)) => link,
                    ("format", Ok(format)) => {
                        if let Some((_, known)) = sources.last_mut() {
                            *known = format.to_ascii_lowercase();
                        }
                        continue;
                    }
                    _ => continue,
                }
            }
            _ => continue,
        };
        if let Ok(url) = base.join(&link) {
            let extension = url.path().rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
            sources.push((url.into(), extension));
        }
    }
    sources.retain(|(url, format)| {
        ["https:", "data:", "file:"]
            .iter()
            .any(|scheme| url.starts_with(scheme))
            && !matches!(format.as_str(), "svg" | "eot" | "embedded-opentype")
    });
    sources.into_iter().map(|(url, _)| url).collect()
}

pub(super) struct Loaded {
    pub url: String,
    pub css: String,
}

pub(super) struct Builder<L: FnMut(&str) -> Option<Loaded>> {
    pub load: L,
    pub sheets: Vec<Sheet>,
    pub fonts: Vec<FontFace>,
    pub problems: Vec<(String, String)>,
    visited: usize,
    bytes: usize,
}

impl<L: FnMut(&str) -> Option<Loaded>> Builder<L> {
    pub fn new(load: L) -> Self {
        Self {
            load,
            sheets: Vec::new(),
            fonts: Vec::new(),
            problems: Vec::new(),
            visited: 0,
            bytes: 0,
        }
    }

    pub fn add(&mut self, css: &str, base: &Url, origin: &Origin) {
        self.expand(css, base, origin, &[], &mut vec![base.to_string()]);
    }

    fn expand(&mut self, css: &str, base: &Url, origin: &Origin, wrappers: &[String], parents: &mut Vec<String>) {
        self.visited += 1;
        self.bytes += css.len();
        if self.visited > MAX_SHEETS || self.bytes > MAX_TOTAL_BYTES {
            self.problems.push((
                base.to_string(),
                t!("The enabled themes load too many style sheets.").to_owned(),
            ));
            return;
        }
        let (imports, rest) = split_imports(css);
        for import in imports {
            let Some(url) = base.join(&import.url).ok().and_then(|url| normalize_link(url.as_str())) else {
                self.problems
                    .push((import.url, t!("Themes can only import https links.").to_owned()));
                continue;
            };
            if parents.contains(&url) {
                continue;
            }
            if parents.len() > MAX_IMPORT_DEPTH {
                self.problems
                    .push((url, t!("The theme nests its imports too deeply.").to_owned()));
                continue;
            }
            let Some(loaded) = (self.load)(&url) else { continue };
            let Ok(loaded_base) = Url::parse(&loaded.url) else {
                continue;
            };
            let inner: Vec<_> = wrappers.iter().cloned().chain(import.wrappers).collect();
            parents.push(url);
            self.expand(&loaded.css, &loaded_base, origin, &inner, parents);
            parents.pop();
        }
        self.fonts.extend(font_faces(&rest, base));
        if rest.trim().is_empty() {
            return;
        }
        let css = wrappers
            .iter()
            .rev()
            .fold(rest, |css, wrapper| format!("{wrapper} {{\n{css}\n}}"));
        self.sheets.push(Sheet {
            css,
            base_url: Some(base.to_string()),
            origin: origin.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(root: &str, files: &[(&str, &str)]) -> (Vec<String>, Vec<(String, String)>) {
        let mut builder = Builder::new(|url: &str| {
            let (_, css) = files
                .iter()
                .find(|(name, _)| url == format!("https://t.example/{name}"))?;
            Some(Loaded {
                url: url.to_owned(),
                css: (*css).to_owned(),
            })
        });
        let base = Url::parse("https://t.example/root.css").unwrap();
        builder.add(root, &base, &Origin::Theme("root".into()));
        (
            builder.sheets.into_iter().map(|s| s.css.trim().to_owned()).collect(),
            builder.problems,
        )
    }

    #[test]
    fn links_are_normalized() {
        let raw = "https://raw.githubusercontent.com/o/r/main/a/b.css";
        for link in [
            "https://github.com/o/r/blob/main/a/b.css#L4",
            " https://github.com/o/r/raw/main/a/b.css",
            raw,
        ] {
            assert_eq!(normalize_link(link).as_deref(), Some(raw));
        }
        assert_eq!(
            normalize_link("https://x.example/a.css?b").as_deref(),
            Some("https://x.example/a.css?b")
        );
        for bad in [
            "http://x.example/a.css",
            "file:///c:/a.css",
            "a.css",
            "https://u:p@x.example/a.css",
        ] {
            assert_eq!(normalize_link(bad), None, "{bad}");
        }
    }

    #[test]
    fn imports_come_first_and_in_order() {
        let root =
            "@charset \"utf-8\";/* @import 'no.css'; */@import url(a.css);\n@import 'b.css';p{}@import 'late.css';";
        let files = [
            ("a.css", "a{}"),
            ("b.css", "@import \"c.css\";b{}"),
            ("c.css", "c{}"),
            ("late.css", "late{}"),
        ];
        let (sheets, problems) = build(root, &files);
        assert_eq!(sheets[..3], ["a{}", "c{}", "b{}"]);
        assert!(sheets[3].starts_with("@charset") && sheets[3].contains("p{}") && !sheets[3].contains("url(a.css)"));
        assert_eq!((sheets.len(), problems.len()), (4, 0));
    }

    #[test]
    fn semicolons_in_urls_and_conditions_are_kept() {
        let (imports, rest) = split_imports(
            "@import url('https://f.example/css2?family=A:wght@400;500&display=swap');@import url(https://f.example/b;c) screen and (min-width: 2px);@import 'd' layer(x) supports(display: grid) print;a{}",
        );
        assert_eq!(
            imports[0].url,
            "https://f.example/css2?family=A:wght@400;500&display=swap"
        );
        assert_eq!(
            (imports[1].url.as_str(), rest.as_str()),
            ("https://f.example/b;c", "a{}")
        );
        assert_eq!(imports[1].wrappers, ["@media screen and (min-width: 2px)"]);
        assert_eq!(
            imports[2].wrappers,
            ["@layer x", "@supports (display: grid)", "@media print"]
        );
        let (sheets, _) = build(
            "@import 'a.css' print;",
            &[("a.css", "@import 'b.css';a{}"), ("b.css", "b{}")],
        );
        assert_eq!(sheets, ["@media print {\nb{}\n}", "@media print {\na{}\n}"]);
    }

    #[test]
    fn cycles_and_floods_end() {
        let files = [
            ("a.css", "@import 'b.css';a{}"),
            ("b.css", "@import 'a.css';@import 'root.css';b{}"),
        ];
        assert_eq!(
            build("@import 'a.css';@import 'root.css';r{}", &files),
            (["b{}", "a{}", "r{}"].map(str::to_owned).to_vec(), Vec::new())
        );

        let chain: Vec<_> = (0..20)
            .map(|n| (format!("{n}.css"), format!("@import '{}.css';x{{}}", n + 1)))
            .collect();
        let chain: Vec<_> = chain.iter().map(|(name, css)| (name.as_str(), css.as_str())).collect();
        let (sheets, problems) = build("@import '0.css';", &chain);
        assert_eq!((sheets.len(), problems.len()), (MAX_IMPORT_DEPTH, 1));

        let wide = "@import 'w.css?1';@import 'w.css?2';@import 'w.css?3';w{}";
        let mut builder = Builder::new(|url: &str| {
            Some(Loaded {
                url: url.to_owned(),
                css: wide.replace(".css?", &format!("{}.css?", url.len())),
            })
        });
        builder.add(
            wide,
            &Url::parse("https://t.example/root.css").unwrap(),
            &Origin::QuickCss,
        );
        assert!(builder.sheets.len() <= MAX_SHEETS && !builder.problems.is_empty());
    }

    #[test]
    fn insecure_imports_are_reported() {
        let (sheets, problems) = build("@import 'http://t.example/a.css';@import 'file:///c:/x.css';r{}", &[]);
        assert_eq!((sheets.len(), problems.len()), (1, 2));
    }

    #[test]
    fn font_faces_resolve_their_urls() {
        let css = "@font-face{font-family:'My Font';font-weight:100 900;src:local('My Font'),url(f/a.eot),url(f/a.woff2) format('woff2'),url(\"/b.svg#x\") format(\"svg\"),url(b.ttf)}
            a{b:c}@FONT-FACE{font-family:Two;src:url(http://x.example/a.ttf)}@font-face{font-family:Three;src:url(data:font/woff2;base64,AAAA);unicode-range:U+0-FF}";
        let faces = font_faces(css, &Url::parse("https://t.example/css/x.css").unwrap());
        assert_eq!(faces.len(), 2);
        assert_eq!(
            (faces[0].family.as_str(), faces[0].weight.as_str()),
            ("My Font", "100 900")
        );
        assert_eq!(
            faces[0].sources,
            ["https://t.example/css/f/a.woff2", "https://t.example/css/b.ttf"]
        );
        assert_eq!(faces[1].unicode_range.as_deref(), Some("U+0-FF"));
        assert_eq!(faces[1].sources, ["data:font/woff2;base64,AAAA"]);
    }
}
