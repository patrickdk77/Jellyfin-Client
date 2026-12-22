use std::sync::Arc;

use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, Delimiter, ParseError, Parser, ParserInput, ParserState,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, SourceLocation, StyleSheetParser, Token,
    match_ignore_ascii_case,
};

use crate::{
    animation::{Keyframe, Keyframes},
    media::Query,
    property::{Longhands, PropSet, Property},
    selector::{Complex, Part, SelectorParser},
    style::FontStyle,
    url,
    value::{Context, FontWeight, Result, Value, invalid, keyword},
};

const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Origin {
    Base,
    #[default]
    Theme,
    Plugin,
    User,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Sheet<'a> {
    pub css: &'a str,
    pub origin: Origin,
    pub base_url: Option<&'a str>,
    pub media: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiagnosticKind {
    Selector,
    Property,
    Value,
    AtRule,
    Syntax,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: u32,
    pub kind: DiagnosticKind,
    pub message: String,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    pub url: Arc<str>,
    pub media: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontSource {
    pub url: Arc<str>,
    pub format: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FontFace {
    pub family: String,
    pub sources: Vec<FontSource>,
    pub weight: (f32, f32),
    pub style: FontStyle,
    pub unicode_range: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wide {
    Inherit,
    Initial,
    Unset,
    Revert,
}

impl Wide {
    fn from_name(name: &str) -> Option<Self> {
        Some(match_ignore_ascii_case! { name,
            "inherit" => Self::Inherit,
            "initial" => Self::Initial,
            "unset" => Self::Unset,
            "revert" | "revert-layer" => Self::Revert,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) enum DeclaredValue {
    Custom(Arc<str>, Arc<str>),
    CustomWide(Arc<str>, Wide),
    Longhands(Arc<Longhands>),
    Deferred(Property, Arc<str>),
    Wide(Wide),
}

#[derive(Clone, Debug)]
pub(crate) struct Declaration {
    pub props: PropSet,
    pub important: bool,
    pub value: DeclaredValue,
}

#[derive(Clone, Debug)]
pub(crate) struct Rule {
    pub selectors: Arc<[Complex]>,
    pub declarations: Arc<[Declaration]>,
    pub base_origin: bool,
    pub base_url: Option<Arc<str>>,
    pub media: Option<u32>,
}

#[derive(Debug, Default)]
pub(crate) struct Stylesheet {
    pub rules: Vec<Rule>,
    pub media: Vec<(Option<u32>, Query)>,
    pub fonts: Vec<FontFace>,
    pub imports: Vec<Import>,
    pub keyframes: Vec<Keyframes>,
    pub attributes: Vec<String>,
    pub diagnostics: Option<Vec<Diagnostic>>,
}

impl Stylesheet {
    pub fn add(&mut self, sheet: &Sheet<'_>) {
        let media = sheet.media.map(|media| {
            self.media.push((None, Query::parse_text(media)));
            self.media.len() as u32 - 1
        });
        let mut parser = SheetParser {
            out: self,
            base_origin: sheet.origin == Origin::Base,
            base_url: sheet.base_url.map(Arc::from),
            media,
            parents: None,
            declarations: Vec::new(),
            depth: 0,
            failure: None,
        };
        let mut input = ParserInput::new(sheet.css.trim_start_matches('\u{feff}'));
        let mut input = Parser::new(&mut input);
        let mut errors = Vec::new();
        let mut rules = StyleSheetParser::new(&mut input, &mut parser);
        while let Some(result) = rules.next() {
            let failure = rules.parser.failure.take();
            if let Err((error, source)) = result {
                errors.push((error.location, failure, source));
            }
        }
        parser.report_all(errors);
        if let Some(diagnostics) = &mut self.diagnostics {
            diagnostics.sort_by_key(|diagnostic| diagnostic.line);
        }
    }
}

pub fn diagnostics(css: &str) -> Vec<Diagnostic> {
    let mut out = Stylesheet {
        diagnostics: Some(Vec::new()),
        ..Stylesheet::default()
    };
    out.add(&Sheet {
        css,
        ..Sheet::default()
    });
    out.diagnostics.unwrap_or_default()
}

pub fn imports(css: &str, base_url: Option<&str>) -> Vec<Import> {
    let mut out = Stylesheet::default();
    out.add(&Sheet {
        css,
        base_url,
        ..Sheet::default()
    });
    out.imports
}

pub(crate) fn parse_longhands(property: Property, text: &str) -> Option<Arc<Longhands>> {
    let mut input = ParserInput::new(text);
    property.parse(&mut Parser::new(&mut input)).ok().map(Arc::new)
}

type Failure = (DiagnosticKind, String);

struct SheetParser<'o> {
    out: &'o mut Stylesheet,
    base_origin: bool,
    base_url: Option<Arc<str>>,
    media: Option<u32>,
    parents: Option<Arc<[Complex]>>,
    declarations: Vec<Declaration>,
    depth: usize,
    failure: Option<Failure>,
}

enum AtRule {
    Media(Query),
    Supports(bool),
    Layer,
    FontFace,
    Import(Import),
    Keyframes(Arc<str>),
    Ignored,
}

impl SheetParser<'_> {
    fn report(&mut self, location: SourceLocation, kind: DiagnosticKind, message: &str, source: &str) {
        let Some(diagnostics) = &mut self.out.diagnostics else {
            return;
        };
        let source = source.trim();
        let end = source.char_indices().nth(160).map_or(source.len(), |(end, _)| end);
        diagnostics.push(Diagnostic {
            line: location.line + 1,
            kind,
            message: message.to_owned(),
            source: source[..end].to_owned(),
        });
    }

    fn report_all(&mut self, errors: Vec<(SourceLocation, Option<Failure>, &str)>) {
        for (location, failure, source) in errors {
            match failure {
                Some((kind, message)) => self.report(location, kind, &message, source),
                None => self.report(location, DiagnosticKind::Syntax, "Invalid rule", source),
            }
        }
    }

    fn flush(&mut self) {
        if self.declarations.is_empty() {
            return;
        }
        let Some(selectors) = self.parents.clone() else {
            return;
        };
        let declarations = std::mem::take(&mut self.declarations).into();
        self.out.rules.push(Rule {
            selectors,
            declarations,
            base_origin: self.base_origin,
            base_url: self.base_url.clone(),
            media: self.media,
        });
    }

    fn body(&mut self, input: &mut Parser<'_, '_>) {
        if self.depth >= MAX_DEPTH {
            while input.next().is_ok() {}
            return;
        }
        self.depth += 1;
        let mut errors = Vec::new();
        let mut body = RuleBodyParser::new(input, self);
        while let Some(result) = body.next() {
            let failure = body.parser.failure.take();
            if let Err((error, source)) = result {
                errors.push((error.location, failure, source));
            }
        }
        self.report_all(errors);
        self.flush();
        self.depth -= 1;
    }

    fn declaration<'i>(&mut self, name: &str, input: &mut Parser<'i, '_>) -> Result<'i, Declaration> {
        let custom = name.starts_with("--");
        input.skip_whitespace();
        let start = input.state();
        loop {
            match input.next() {
                Ok(Token::CurlyBracketBlock) if !custom => return Err(invalid(input)),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        let text = input.slice_from(start.position());
        let lower = |text: &str, name: &str| {
            text.as_bytes()
                .windows(name.len())
                .any(|window| window.eq_ignore_ascii_case(name.as_bytes()))
        };
        let deferred = lower(text, "var(") || lower(text, "env(");
        if lower(text, "attr(") {
            for part in text.split("attr(").skip(1) {
                let end = part.find([',', ')', ' ']).unwrap_or(part.len());
                self.out.attributes.push(part[..end].trim().to_owned());
            }
        }
        if !custom && !deferred {
            let Some(property) = Property::from_name(name) else {
                self.failure = Some((DiagnosticKind::Property, format!("Unsupported property {name}")));
                return Err(invalid(input));
            };
            input.reset(&start);
            let value = input.parse_until_before(Delimiter::Bang, |input| {
                let wide = input.try_parse(|input| {
                    let wide = Wide::from_name(input.expect_ident()?).ok_or_else(|| invalid(input))?;
                    input.expect_exhausted()?;
                    Ok::<_, ParseError<'i, ()>>(wide)
                });
                match wide {
                    Ok(wide) => Ok(DeclaredValue::Wide(wide)),
                    Err(_) => property
                        .parse(input)
                        .map(|longhands| DeclaredValue::Longhands(Arc::new(longhands))),
                }
            });
            let important = input.try_parse(cssparser::parse_important).is_ok();
            let (Ok(value), true) = (value, input.is_exhausted()) else {
                while input.next().is_ok() {}
                let value = input.slice_from(start.position()).trim();
                self.failure = Some((DiagnosticKind::Value, format!("Invalid value for {name}: {value}")));
                return Err(invalid(input));
            };
            return Ok(Declaration {
                props: property.props(),
                important,
                value,
            });
        }
        let mut plain = String::new();
        let mut rest = text;
        while let Some((before, after)) = rest.split_once("/*") {
            plain.push_str(before);
            rest = after.split_once("*/").map_or("", |(_, after)| after);
        }
        plain.push_str(rest);
        let mut text = plain.trim();
        let mut important = false;
        if let Some((value, flag)) = text.rsplit_once('!')
            && flag.trim().eq_ignore_ascii_case("important")
        {
            important = true;
            text = value.trim_end();
        }
        if custom {
            let name = Arc::from(name);
            return Ok(Declaration {
                props: PropSet::EMPTY,
                important,
                value: match Wide::from_name(text) {
                    Some(wide) => DeclaredValue::CustomWide(name, wide),
                    None => DeclaredValue::Custom(name, text.into()),
                },
            });
        }
        let Some(property) = Property::from_name(name) else {
            self.failure = Some((DiagnosticKind::Property, format!("Unsupported property {name}")));
            return Err(invalid(input));
        };
        Ok(Declaration {
            props: property.props(),
            important,
            value: DeclaredValue::Deferred(property, text.into()),
        })
    }

    fn supports<'i>(&mut self, input: &mut Parser<'i, '_>, depth: usize) -> Result<'i, bool> {
        if depth > MAX_DEPTH {
            return Err(invalid(input));
        }
        if keyword(input, &["not"]) {
            return Ok(!self.supports_primary(input, depth)?);
        }
        let mut result = self.supports_primary(input, depth)?;
        while !input.is_exhausted() {
            if keyword(input, &["and"]) {
                result &= self.supports_primary(input, depth)?;
            } else if keyword(input, &["or"]) {
                result |= self.supports_primary(input, depth)?;
            } else {
                return Err(invalid(input));
            }
        }
        Ok(result)
    }

    fn supports_primary<'i>(&mut self, input: &mut Parser<'i, '_>, depth: usize) -> Result<'i, bool> {
        match input.next()?.clone() {
            Token::Function(name) => input.parse_nested_block(|input| {
                let supported = name.eq_ignore_ascii_case("selector")
                    && SelectorParser::default()
                        .complex(input, false)
                        .is_ok_and(|selector| selector.part != Part::Inert);
                while input.next().is_ok() {}
                Ok(supported)
            }),
            Token::ParenthesisBlock => input.parse_nested_block(|input| {
                let state = input.state();
                let declared = input.try_parse(|input| {
                    let name = input.expect_ident_cloned()?;
                    input.expect_colon()?;
                    Ok::<_, ParseError<'i, ()>>(name)
                });
                if let Ok(name) = declared {
                    let supported = self.declaration(&name.to_ascii_lowercase(), input).is_ok();
                    self.failure = None;
                    while input.next().is_ok() {}
                    return Ok(supported);
                }
                input.reset(&state);
                self.supports(input, depth + 1)
            }),
            _ => Err(invalid(input)),
        }
    }
}

impl<'i> DeclarationParser<'i> for SheetParser<'_> {
    type Declaration = ();
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
        _: &ParserState,
    ) -> std::result::Result<(), ParseError<'i, ()>> {
        self.failure = None;
        let declaration = if name.starts_with("--") {
            self.declaration(&name, input)?
        } else {
            self.declaration(&name.to_ascii_lowercase(), input)?
        };
        self.declarations.push(declaration);
        Ok(())
    }
}

impl<'i> QualifiedRuleParser<'i> for SheetParser<'_> {
    type Prelude = (Vec<Complex>, Vec<String>);
    type QualifiedRule = ();
    type Error = ();

    fn parse_prelude<'t>(
        &mut self,
        input: &mut Parser<'i, 't>,
    ) -> std::result::Result<Self::Prelude, ParseError<'i, ()>> {
        let nests = |parent: &Complex| parent.part == Part::Element;
        let parents = self.parents.as_ref().map(|parents| {
            if parents.iter().all(nests) {
                parents.clone()
            } else {
                parents.iter().filter(|parent| nests(parent)).cloned().collect()
            }
        });
        let parser = SelectorParser {
            parents,
            ..SelectorParser::default()
        };
        parser.list(input)
    }

    fn parse_block<'t>(
        &mut self,
        (selectors, dropped): Self::Prelude,
        start: &ParserState,
        input: &mut Parser<'i, 't>,
    ) -> std::result::Result<(), ParseError<'i, ()>> {
        self.failure = None;
        for selector in dropped {
            let message = format!("Unsupported selector {selector}");
            self.report(start.source_location(), DiagnosticKind::Selector, &message, &selector);
        }
        if selectors.is_empty() {
            while input.next().is_ok() {}
            return Ok(());
        }
        self.flush();
        let parents = self.parents.replace(selectors.into());
        self.body(input);
        self.parents = parents;
        Ok(())
    }
}

impl<'i> AtRuleParser<'i> for SheetParser<'_> {
    type Prelude = AtRule;
    type AtRule = ();
    type Error = ();

    fn parse_prelude<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
    ) -> std::result::Result<AtRule, ParseError<'i, ()>> {
        self.failure = None;
        let rule = match_ignore_ascii_case! { &name,
            "media" => AtRule::Media(Query::list(input)),
            "supports" => AtRule::Supports(self.supports(input, 0).unwrap_or(false)),
            "layer" => AtRule::Layer,
            "font-face" => AtRule::FontFace,
            "import" => {
                let url = input.expect_url_or_string()?;
                loop {
                    let skipped = input.try_parse(|input| {
                        let layered = match input.next()? {
                            Token::Ident(name) => name.eq_ignore_ascii_case("layer"),
                            Token::Function(name) => {
                                name.eq_ignore_ascii_case("layer") || name.eq_ignore_ascii_case("supports")
                            }
                            _ => false,
                        };
                        if !layered {
                            return Err(invalid(input));
                        }
                        let _ = input.try_parse(|input| {
                            input.parse_nested_block(|input| -> std::result::Result<(), ParseError<'i, ()>> {
                                while input.next().is_ok() {}
                                Ok(())
                            })
                        });
                        Ok(())
                    });
                    if skipped.is_err() {
                        break;
                    }
                }
                let start = input.position();
                while input.next().is_ok() {}
                let media = input.slice_from(start).trim();
                AtRule::Import(Import {
                    url: url::resolve(self.base_url.as_deref(), &url),
                    media: (!media.is_empty()).then(|| media.to_owned()),
                })
            },
            "keyframes" | "-webkit-keyframes" => AtRule::Keyframes(Arc::from(&**input.expect_ident_or_string()?)),
            "-moz-keyframes" | "-o-keyframes" | "charset" | "page" | "property"
                | "namespace" | "counter-style" | "font-feature-values" | "view-transition" => AtRule::Ignored,
            _ => {
                self.failure = Some((DiagnosticKind::AtRule, format!("Unsupported rule @{name}")));
                return Err(invalid(input));
            },
        };
        while input.next().is_ok() {}
        Ok(rule)
    }

    fn rule_without_block(&mut self, prelude: AtRule, _: &ParserState) -> std::result::Result<(), ()> {
        match prelude {
            AtRule::Import(import) => self.out.imports.push(import),
            AtRule::Layer | AtRule::Ignored => {}
            _ => return Err(()),
        }
        Ok(())
    }

    fn parse_block<'t>(
        &mut self,
        prelude: AtRule,
        _: &ParserState,
        input: &mut Parser<'i, 't>,
    ) -> std::result::Result<(), ParseError<'i, ()>> {
        match prelude {
            AtRule::Media(query) => {
                self.flush();
                self.out.media.push((self.media, query));
                let media = self.media.replace(self.out.media.len() as u32 - 1);
                self.body(input);
                self.media = media;
            }
            AtRule::Supports(true) | AtRule::Layer => {
                self.flush();
                self.body(input);
            }
            AtRule::FontFace => {
                let mut face = FaceParser {
                    base_url: self.base_url.as_deref(),
                    face: FontFace {
                        family: String::new(),
                        sources: Vec::new(),
                        weight: (400.0, 400.0),
                        style: FontStyle::Normal,
                        unicode_range: None,
                    },
                };
                for _ in RuleBodyParser::new(input, &mut face) {}
                if !face.face.family.is_empty() && !face.face.sources.is_empty() {
                    self.out.fonts.push(face.face);
                }
            }
            AtRule::Keyframes(name) => {
                let mut parser = FrameParser {
                    sheet: self,
                    frames: Vec::new(),
                    declarations: None,
                };
                parser.body(input);
                let mut frames = parser.frames;
                frames.sort_by(|a, b| a.offset.total_cmp(&b.offset));
                self.out.keyframes.push(Keyframes {
                    name,
                    frames,
                    base_url: self.base_url.clone(),
                    media: self.media,
                    base_origin: self.base_origin,
                });
            }
            AtRule::Supports(false) | AtRule::Import(_) | AtRule::Ignored => while input.next().is_ok() {},
        }
        Ok(())
    }
}

impl RuleBodyItemParser<'_, (), ()> for SheetParser<'_> {
    fn parse_declarations(&self) -> bool {
        self.parents.is_some()
    }

    fn parse_qualified(&self) -> bool {
        true
    }
}

struct FrameParser<'a, 'o> {
    sheet: &'a mut SheetParser<'o>,
    frames: Vec<Keyframe>,
    declarations: Option<Vec<Declaration>>,
}

impl FrameParser<'_, '_> {
    fn body(&mut self, input: &mut Parser<'_, '_>) {
        let mut errors = Vec::new();
        let mut body = RuleBodyParser::new(input, self);
        while let Some(result) = body.next() {
            let failure = body.parser.sheet.failure.take();
            if let Err((error, source)) = result {
                errors.push((error.location, failure, source));
            }
        }
        self.sheet.report_all(errors);
    }
}

impl<'i> DeclarationParser<'i> for FrameParser<'_, '_> {
    type Declaration = ();
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
        _: &ParserState,
    ) -> std::result::Result<(), ParseError<'i, ()>> {
        self.sheet.failure = None;
        let declaration = self.sheet.declaration(&name.to_ascii_lowercase(), input)?;
        if let Some(declarations) = &mut self.declarations
            && !declaration.important
        {
            declarations.push(declaration);
        }
        Ok(())
    }
}

impl<'i> QualifiedRuleParser<'i> for FrameParser<'_, '_> {
    type Prelude = Vec<f32>;
    type QualifiedRule = ();
    type Error = ();

    fn parse_prelude<'t>(&mut self, input: &mut Parser<'i, 't>) -> std::result::Result<Vec<f32>, ParseError<'i, ()>> {
        if self.declarations.is_some() {
            return Err(invalid(input));
        }
        input.parse_comma_separated(|input| {
            let offset = if keyword(input, &["from"]) {
                0.0
            } else if keyword(input, &["to"]) {
                1.0
            } else {
                input.expect_percentage()?
            };
            if !(0.0..=1.0).contains(&offset) {
                return Err(invalid(input));
            }
            Ok(offset)
        })
    }

    fn parse_block<'t>(
        &mut self,
        offsets: Vec<f32>,
        _: &ParserState,
        input: &mut Parser<'i, 't>,
    ) -> std::result::Result<(), ParseError<'i, ()>> {
        self.declarations = Some(Vec::new());
        self.body(input);
        let declarations = self.declarations.take().unwrap_or_default();
        for offset in offsets {
            match self.frames.iter_mut().find(|frame| frame.offset == offset) {
                Some(frame) => frame.declarations.extend(declarations.iter().cloned()),
                None => self.frames.push(Keyframe {
                    offset,
                    declarations: declarations.clone(),
                }),
            }
        }
        Ok(())
    }
}

impl AtRuleParser<'_> for FrameParser<'_, '_> {
    type Prelude = ();
    type AtRule = ();
    type Error = ();
}

impl RuleBodyItemParser<'_, (), ()> for FrameParser<'_, '_> {
    fn parse_declarations(&self) -> bool {
        self.declarations.is_some()
    }

    fn parse_qualified(&self) -> bool {
        true
    }
}

struct FaceParser<'a> {
    base_url: Option<&'a str>,
    face: FontFace,
}

impl<'i> DeclarationParser<'i> for FaceParser<'_> {
    type Declaration = ();
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
        _: &ParserState,
    ) -> std::result::Result<(), ParseError<'i, ()>> {
        match_ignore_ascii_case! { &name,
            "font-family" => {
                if let Ok(name) = input.try_parse(|input| input.expect_string_cloned()) {
                    self.face.family = name.to_string();
                } else {
                    let start = input.position();
                    while input.next().is_ok() {}
                    input.slice_from(start).trim().clone_into(&mut self.face.family);
                }
            },
            "src" => {
                let sources = input.parse_comma_separated(|input| {
                    let url = input.try_parse(|input| input.expect_url()).ok();
                    let mut format = None;
                    while let Ok(token) = input.next().cloned() {
                        if matches!(&token, Token::Function(name) if name.eq_ignore_ascii_case("format")) {
                            format = Some(input.parse_nested_block(|input| {
                                let format = input.expect_ident_or_string()?.to_ascii_lowercase();
                                while input.next().is_ok() {}
                                Ok::<_, ParseError<'i, ()>>(format)
                            })?);
                        }
                    }
                    Ok::<_, ParseError<'i, ()>>(url.map(|url| FontSource {
                        url: url::resolve(self.base_url, &url),
                        format,
                    }))
                })?;
                self.face.sources = sources.into_iter().flatten().collect();
            },
            "font-weight" => {
                let low = FontWeight::compute(&FontWeight::parse(input)?, &Context::PROBE);
                let high = input
                    .try_parse(FontWeight::parse)
                    .map_or(low, |weight| FontWeight::compute(&weight, &Context::PROBE));
                self.face.weight = (low, high);
            },
            "font-style" => {
                self.face.style = FontStyle::parse(input)?;
                while input.next().is_ok() {}
            },
            "unicode-range" => {
                let start = input.position();
                while input.next().is_ok() {}
                self.face.unicode_range = Some(input.slice_from(start).trim().to_owned());
            },
            _ => while input.next().is_ok() {},
        }
        Ok(())
    }
}

impl QualifiedRuleParser<'_> for FaceParser<'_> {
    type Prelude = ();
    type QualifiedRule = ();
    type Error = ();
}

impl AtRuleParser<'_> for FaceParser<'_> {
    type Prelude = ();
    type AtRule = ();
    type Error = ();
}

impl RuleBodyItemParser<'_, (), ()> for FaceParser<'_> {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}

#[derive(Default)]
pub(crate) struct Substitution {
    pub text: String,
}

const MAX_TEXT: usize = 1 << 16;

impl Substitution {
    pub fn run(&mut self, text: &str, depth: usize, lookup: &mut dyn FnMut(&str) -> Option<Arc<str>>) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let bytes = text.as_bytes();
        let is_name = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'%') || !b.is_ascii();
        let mut copied = 0;
        let mut index = 0;
        while index < bytes.len() {
            match bytes[index] {
                b'\\' => index += 2,
                quote @ (b'"' | b'\'') => index = skip_string(bytes, index, quote),
                b'v' | b'V' | b'e' | b'E'
                    if (index == 0 || !is_name(bytes[index - 1]))
                        && bytes.get(index..index + 4).is_some_and(|name| {
                            name.eq_ignore_ascii_case(b"var(") || name.eq_ignore_ascii_case(b"env(")
                        }) =>
                {
                    self.text.push_str(&text[copied..index]);
                    let variable = bytes[index].eq_ignore_ascii_case(&b'v');
                    let start = index + 4;
                    let mut end = start;
                    let mut open = 1;
                    let mut comma = None;
                    while end < bytes.len() {
                        match bytes[end] {
                            b'\\' => end += 1,
                            quote @ (b'"' | b'\'') => {
                                end = skip_string(bytes, end, quote);
                                continue;
                            }
                            b'(' => open += 1,
                            b')' => {
                                open -= 1;
                                if open == 0 {
                                    break;
                                }
                            }
                            b',' if open == 1 && comma.is_none() => comma = Some(end),
                            _ => {}
                        }
                        end += 1;
                    }
                    let end = end.min(bytes.len());
                    let name = text[start..comma.unwrap_or(end)].trim();
                    let value = if variable {
                        lookup(name)
                    } else {
                        name.starts_with("safe-area-inset-").then(|| Arc::from("0px"))
                    };
                    let joint = self.text.len();
                    match (value, comma) {
                        (Some(value), _) => self.text.push_str(&value),
                        (None, Some(comma)) => {
                            if !self.run(text[comma + 1..end].trim(), depth + 1, lookup) {
                                return false;
                            }
                        }
                        (None, None) => return false,
                    }
                    if self.text.len() > MAX_TEXT {
                        return false;
                    }
                    let pair = (self.text.as_bytes()[..joint].last(), self.text.as_bytes().get(joint));
                    if matches!(pair, (Some(left), Some(right)) if is_name(*left) && is_name(*right)) {
                        self.text.insert_str(joint, "/**/");
                    }
                    index = (end + 1).min(bytes.len());
                    copied = index;
                    let pair = (self.text.as_bytes().last(), bytes.get(index));
                    if matches!(pair, (Some(left), Some(right)) if is_name(*left) && is_name(*right)) {
                        self.text.push_str("/**/");
                    }
                }
                _ => index += 1,
            }
        }
        self.text.push_str(&text[copied..]);
        self.text.len() <= MAX_TEXT
    }
}

fn skip_string(bytes: &[u8], start: usize, quote: u8) -> usize {
    let mut index = start + 1;
    while index < bytes.len() && bytes[index] != quote {
        index += if bytes[index] == b'\\' { 2 } else { 1 };
    }
    index + 1
}
