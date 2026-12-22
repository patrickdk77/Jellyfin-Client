use std::sync::Arc;

use crate::*;

struct Spec {
    tag: String,
    id: String,
    classes: Vec<String>,
    attributes: Vec<(String, String)>,
    state: State,
    siblings: SiblingInfo,
}

impl Spec {
    fn parse(text: &str) -> Self {
        let (text, siblings) = match text.split_once('@') {
            Some((text, place)) => {
                let (index, count) = place.split_once('/').unwrap();
                let siblings = SiblingInfo::new(index.parse().unwrap(), count.parse().unwrap());
                (text, siblings)
            }
            None => (text, SiblingInfo::ONLY),
        };
        let mut spec = Self {
            tag: "div".into(),
            id: String::new(),
            classes: Vec::new(),
            attributes: Vec::new(),
            state: State::default(),
            siblings,
        };
        let mut rest = text;
        while !rest.is_empty() {
            let end = rest[1..].find(['.', '#', '[', ':']).map_or(rest.len(), |end| end + 1);
            let (part, tail) = rest.split_at(end);
            rest = tail;
            match part.as_bytes()[0] {
                b'.' => spec.classes.push(part[1..].into()),
                b'#' => spec.id = part[1..].into(),
                b'[' => {
                    let (name, value) = part[1..part.len() - 1].split_once('=').unwrap();
                    spec.attributes.push((name.into(), value.into()));
                }
                b':' => match &part[1..] {
                    "hover" => spec.state.hover = true,
                    "focus" => spec.state.focus = true,
                    "checked" => spec.state.checked = true,
                    "disabled" => spec.state.disabled = true,
                    "empty" => spec.state.empty = true,
                    other => panic!("{other}"),
                },
                _ => spec.tag = part.into(),
            }
        }
        spec
    }

    fn with<R>(&self, outline: Option<(&Arc<Outline>, usize)>, run: impl FnOnce(&ElementInfo<'_>) -> R) -> R {
        let classes: Vec<&str> = self.classes.iter().map(String::as_str).collect();
        let attributes: Vec<(&str, &str)> = self.attributes.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        run(&ElementInfo {
            tag: &self.tag,
            id: &self.id,
            classes: &classes,
            attributes: &attributes,
            state: self.state,
            outline,
        })
    }
}

fn compile(css: &str) -> Engine {
    Engine::compile(&[Sheet {
        css,
        ..Sheet::default()
    }])
}

fn walk<R>(engine: &Engine, env: &Env, path: &str, run: impl FnOnce(&mut Walker<'_>, Arc<ComputedStyle>) -> R) -> R {
    let mut cache = StyleCache::default();
    let mut walker = Walker::new(engine, env, &mut cache);
    let mut style = Arc::default();
    let mut previous = false;
    let parent = if path.contains(" + ") { "main" } else { "" };
    for text in parent.split_whitespace().chain(path.split_whitespace()) {
        if text == "+" {
            walker.leave();
            previous = true;
            continue;
        }
        let mut spec = Spec::parse(text);
        if previous && spec.siblings == SiblingInfo::ONLY {
            spec.siblings = SiblingInfo::new(1, 2);
        }
        previous = false;
        style = spec.with(None, |info| walker.enter(info, spec.siblings));
    }
    run(&mut walker, style)
}

fn style(css: &str, path: &str) -> Arc<ComputedStyle> {
    walk(&compile(css), &Env::default(), path, |_, style| style)
}

fn root(declarations: &str) -> Arc<ComputedStyle> {
    style(&format!(".t {{ {declarations} }}"), ".t")
}

fn matches(selector: &str, path: &str) -> bool {
    let by_rule = style(&format!("{selector} {{ order: 7 }}"), path).order == 7;
    let engine = compile("");
    let standalone = walk(&engine, &Env::default(), path, |walker, _| {
        walker.matches(&Selector::parse(selector).unwrap())
    });
    assert_eq!(by_rule, standalone, "{selector} on {path}");
    by_rule
}

fn color(text: &str) -> [u8; 4] {
    let Rgba { r, g, b, a } = Rgba::parse(text).unwrap_or_else(|| panic!("{text}"));
    [r, g, b, a].map(|channel| (channel * 255.0).round() as u8)
}

const RED: Rgba = Rgba::new(1.0, 0.0, 0.0, 1.0);
const BLUE: Rgba = Rgba::new(0.0, 0.0, 1.0, 1.0);

#[test]
fn simple_selectors() {
    for (selector, path, expected) in [
        ("div", ".a", true),
        ("DIV.a", ".a", true),
        ("span", ".a", false),
        ("#x.a.b", ".b.a#x", true),
        ("#x.a.b", ".a#x", false),
        ("*", ".a", true),
        ("*.a", ".a", true),
        ("[data-type]", "[data-type=Movie]", true),
        ("[data-type=Movie]", "[data-type=Movie]", true),
        ("[data-type=movie]", "[data-type=Movie]", false),
        ("[data-type=movie i]", "[data-type=Movie]", true),
        ("[data-type^='Mo']", "[data-type=Movie]", true),
        ("[data-type$='ie']", "[data-type=Movie]", true),
        ("[data-type*='ovi']", "[data-type=Movie]", true),
        ("[data-type*='']", "[data-type=Movie]", false),
        ("[lang|=en]", "[lang=en-GB]", true),
        ("[class~=b]", ".a.b", true),
        ("[class*='ard']", ".card", true),
        ("[class^='card']", ".x.card", false),
        ("[id=x]", "#x", true),
        (".a:hover", ".a:hover", true),
        (".a:hover", ".a", false),
        (":checked", ":checked", true),
        (":disabled", ":disabled", true),
        (":enabled", ":disabled", false),
        (":empty", ":empty", true),
        (":root", "html", true),
        (":root", "html body", false),
        ("a:any-link", "a", true),
    ] {
        assert_eq!(matches(selector, path), expected, "{selector} on {path}");
    }
}

#[test]
fn combinators_backtrack() {
    for (selector, path, expected) in [
        (".a .c", ".a .b .c", true),
        (".a > .c", ".a .b .c", false),
        (".a > .b .c", ".a .b .x .b .c", true),
        (".a > .b .c", ".x .b .a .x .c", false),
        (".a .b > .c", ".a .b .c", true),
        (".a > .b > .c", ".a .b .b .c", false),
        (".a .b > .d .c", ".a .b .d .x .d .c", true),
        (".p + .c", ".p + .c", true),
        (".p + .c", ".p + .x@1/3 + .c@2/3", false),
        (".p ~ .c", ".p@0/3 + .x@1/3 + .c@2/3", true),
        (".a > .p ~ .c", ".a .p@0/3 + .x@1/3 + .c@2/3", true),
        (".a > .p ~ .c", ".b .p@0/3 + .x@1/3 + .c@2/3", false),
        (".q ~ .p + .c", ".q@0/3 + .p@1/3 + .c@2/3", true),
        (".a .p + .b .c", ".a .p + .b .x .b .c", true),
    ] {
        assert_eq!(matches(selector, path), expected, "{selector} on {path}");
    }
}

#[test]
fn deep_descendants_stay_fast() {
    let selector = ".a ".repeat(30) + ".z .q";
    let path = ".a ".repeat(200) + ".q";
    assert!(!matches(&selector, &path));
}

#[test]
fn structural_pseudo_classes() {
    for (selector, path, expected) in [
        (":first-child", ".a@0/3", true),
        (":last-child", ".a@2/3", true),
        (":only-child", ".a@0/1", true),
        (":only-child", ".a@0/2", false),
        (":nth-child(odd)", ".a@2/5", true),
        (":nth-child(2n)", ".a@2/5", false),
        (":nth-child(-n+3)", ".a@2/5", true),
        (":nth-child(-n + 3)", ".a@3/5", false),
        (":nth-child(n+3)", ".a@1/5", false),
        (":nth-child(3)", ".a@2/5", true),
        (":nth-last-child(2)", ".a@3/5", true),
        (":first-of-type", ".a@0/3", true),
        (":nth-of-type(2)", ".a@1/3", true),
    ] {
        assert_eq!(matches(selector, path), expected, "{selector} on {path}");
    }
}

#[test]
fn logical_pseudo_classes() {
    for (selector, path, expected) in [
        (":is(.a, .b) .c", ".b .c", true),
        (":is(.a .b, .d) > .c", ".a .b .c", true),
        (":is(.a .b, .d) > .c", ".b .c", false),
        (".c:not(.a .c)", ".a .c", false),
        (".c:not(.a .c)", ".b .c", true),
        (".c:not(.x, .y)", ".c.y", false),
        (".c:not(.x):not(:hover)", ".c", true),
        (".c:not(.x):not(:hover)", ".c:hover", false),
        (":where(.a) .c", ".a .c", true),
        (":is(.a, :bogus) .c", ".a .c", true),
    ] {
        assert_eq!(matches(selector, path), expected, "{selector} on {path}");
    }
}

#[test]
fn has_uses_the_outline() {
    let css = ".a:has(.c) { order: 1 } .a:has(> .c) { order: 2 } .a:has(.b > .c.on) { order: 3 }
        body:has(.missing) { order: 4 } .a:not(:has(.d)) { z-index: 5 } .x .a:has(.x .c) { order: 6 }";
    let engine = compile(css);
    let mut outline = Outline::default();
    let nodes = [
        (None, "body"),
        (Some(0), ".a"),
        (Some(1), ".b"),
        (Some(2), ".c"),
        (Some(0), ".a"),
        (Some(4), ".c"),
        (Some(4), ".d"),
        (Some(0), ".a"),
    ];
    for (parent, text) in nodes {
        let spec = Spec::parse(text);
        spec.with(None, |info| outline.push(parent, info, spec.siblings));
    }
    let outline = Arc::new(outline);
    let env = Env::default();
    let mut cache = StyleCache::default();
    let mut walker = Walker::new(&engine, &env, &mut cache);
    let mut enter = |index: usize| {
        let spec = Spec::parse(nodes[index].1);
        spec.with(Some((&outline, index)), |info| walker.enter(info, spec.siblings))
    };
    assert_eq!(enter(0).order, 0);
    let first = enter(1);
    assert_eq!((first.order, first.z_index), (1, Some(5)));
    let second = enter(4);
    assert_eq!((second.order, second.z_index), (2, None));
    let third = enter(7);
    assert_eq!((third.order, third.z_index), (0, Some(5)));
}

#[test]
fn lenient_selector_lists() {
    let sheet = style(".a, .b:unknown-thing, .c::-webkit-scrollbar { order: 3 }", ".a");
    assert_eq!(sheet.order, 3);
    assert_eq!(style(".c::-webkit-scrollbar { order: 3 }", ".c").order, 0);
    assert_eq!(style("::placeholder { order: 3 }", ".c").order, 0);
    let found = diagnostics(".a,\n.b:unknown-thing { order: 3 }");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, DiagnosticKind::Selector);
}

#[test]
fn specificity_and_order() {
    assert_eq!(style(".a { order: 1 } div { order: 2 }", ".a").order, 1);
    assert_eq!(style(".a { order: 1 } .a { order: 2 }", ".a").order, 2);
    assert_eq!(style("#x { order: 1 } .a.a.a { order: 2 }", ".a#x").order, 1);
    assert_eq!(style(":where(#x) { order: 1 } div { order: 2 }", ".a#x").order, 2);
    assert_eq!(style(":is(#x, .q).a { order: 1 } .a.b { order: 2 }", ".a.b.q").order, 1);
    assert_eq!(
        style(".a { order: 1 !important; order: 3 } #x { order: 2 }", ".a#x").order,
        1
    );
    assert_eq!(style(".a { order: 1; order: bogus }", ".a").order, 1);
}

#[test]
fn origins() {
    let sheets = |importance: &str| {
        let base = format!("#x.a {{ order: 1 {importance} }}");
        let engine = Engine::compile(&[
            Sheet {
                css: "div { order: 2 }",
                origin: Origin::User,
                ..Sheet::default()
            },
            Sheet {
                css: &base,
                origin: Origin::Base,
                ..Sheet::default()
            },
        ]);
        walk(&engine, &Env::default(), ".a#x", |_, style| style.order)
    };
    assert_eq!(sheets(""), 2);
    assert_eq!(sheets("!important"), 1);
}

#[test]
fn nesting() {
    let css = ".a { order: 1; .b { order: 2 } &.c { order: 3 } > .d { order: 4 } .x & { order: 5 }
        &:hover { z-index: 6 } a:hover { order: 9 } @media (min-width: 1px) { opacity: 0.5; .e { order: 7 } }
        .f, .g { &.h { order: 8 } } }";
    for (path, order) in [
        (".a", 1),
        (".a .b", 2),
        (".a.c", 3),
        (".a .d", 4),
        (".a .q .d", 0),
        (".x .a", 5),
        (".a .e", 7),
        (".a .g.h", 8),
        (".g.h", 0),
        (".a a:hover", 9),
    ] {
        assert_eq!(style(css, path).order, order, "{path}");
    }
    assert_eq!(style(css, ".a").opacity, 0.5);
    assert_eq!(style(css, ".a:hover").z_index, Some(6));
}

#[test]
fn media_queries() {
    let env = Env {
        width: 1000.0,
        height: 500.0,
        ..Env::default()
    };
    for (query, expected) in [
        ("(min-width: 1000px)", true),
        ("(max-width: 62em)", false),
        ("(width >= 62.5em)", true),
        ("(500px < width <= 1000px)", true),
        ("(500px < width < 1000px)", false),
        ("screen and (max-height: 500px)", true),
        ("print", false),
        ("not print", true),
        ("not screen and (min-width: 1px)", false),
        ("(orientation: landscape)", true),
        ("(orientation: portrait), (min-width: 1px)", true),
        ("(prefers-color-scheme: dark)", true),
        ("(hover: hover) and (pointer: fine)", true),
        ("(hover: none)", false),
        ("(prefers-reduced-motion: reduce)", false),
        ("(min-aspect-ratio: 16/9)", true),
        ("(max-aspect-ratio: 16/9)", false),
        ("not (min-width: 1px)", false),
        ("((min-width: 1px) or (max-width: 1px)) and (height: 500px)", true),
        ("(unknown-thing: 3)", false),
        ("not (unknown-thing: 3)", false),
        ("only screen and (min-width: 100em)", false),
    ] {
        let engine = compile(&format!("@media {query} {{ .a {{ order: 1 }} }}"));
        let order = walk(&engine, &env, ".a", |_, style| style.order);
        assert_eq!(order == 1, expected, "{query}");
    }
    let nested = compile("@media print { @media (min-width: 1px) { .a { order: 1 } } }");
    assert_eq!(walk(&nested, &env, ".a", |_, style| style.order), 0);
}

#[test]
fn supports() {
    for (condition, expected) in [
        ("(display: grid)", true),
        ("(backdrop-filter: blur(3px))", true),
        ("not (backdrop-filter: blur(3px))", false),
        ("(-webkit-backdrop-filter: none)", true),
        ("(backdrop-filter: url(#x))", false),
        ("(scrollbar-width: thin)", false),
        ("(mask-image: linear-gradient(red, blue))", true),
        ("(mask-mode: alpha)", false),
        ("(clip-path: inset(1px round 2px))", true),
        ("(clip-path: path('M0 0'))", false),
        ("(mix-blend-mode: screen)", true),
        ("(animation-name: x)", true),
        ("(background: conic-gradient(red, blue))", true),
        ("(transform: rotate3d(1, 0, 0, 3deg))", false),
        ("(display: grid) and (not (display: nonsense))", true),
        ("selector(:has(*))", true),
        ("selector(:bogus(*))", false),
        ("(--x: 1)", true),
        ("(color: color-mix(in srgb, red, blue))", true),
    ] {
        let css = format!("@supports {condition} {{ .a {{ order: 1 }} }}");
        assert_eq!(style(&css, ".a").order == 1, expected, "{condition}");
    }
}

#[test]
fn other_at_rules() {
    let css = "@charset \"utf-8\"; @import url('sub/a.css') layer(x) screen; @import \"b.css\";
        @layer one, two; @layer one { .a { order: 1 } } @keyframes x { from { order: 5 } to { order: 6 } }
        @font-face { font-family: 'My Font'; src: local('x'), url(f.woff2) format('woff2'), url(f.ttf);
            font-weight: 100 900; font-style: italic; unicode-range: U+0-FF }
        .a { z-index: 2 }";
    let engine = Engine::compile(&[Sheet {
        css,
        base_url: Some("https://x.dev/t/main.css"),
        ..Sheet::default()
    }]);
    let found = walk(&engine, &Env::default(), ".a", |_, style| (style.order, style.z_index));
    assert_eq!(found, (1, Some(2)));
    let imports = imports(css, Some("https://x.dev/t/main.css"));
    assert_eq!(imports, engine.imports());
    assert_eq!(&*imports[0].url, "https://x.dev/t/sub/a.css");
    assert_eq!(imports[0].media.as_deref(), Some("screen"));
    assert_eq!(imports[1].media, None);
    let font = &engine.fonts()[0];
    assert_eq!(font.family, "My Font");
    assert_eq!(font.sources.len(), 2);
    assert_eq!(&*font.sources[0].url, "https://x.dev/t/f.woff2");
    assert_eq!(font.sources[0].format.as_deref(), Some("woff2"));
    assert_eq!(font.weight, (100.0, 900.0));
    assert_eq!(font.style, FontStyle::Italic);
    assert_eq!(font.unicode_range.as_deref(), Some("U+0-FF"));
}

#[test]
fn custom_properties() {
    let css = ":root { --main: red; --size: 10px; --a: var(--b); --b: var(--a); --self: var(--self, 3);
            --uses: var(--main); --rgb: 255, 0, 0; --empty: }
        .scope { --main: blue }
        .t { color: var(--main); width: calc(var(--size) * 2); order: var(--missing, 4); z-index: var(--a, 5);
            height: var(--missing); margin: var(--missing) 1px; background: rgba(var(--rgb), 1);
            border-color: var(--uses) }";
    let plain = style(css, "html .t");
    assert_eq!(plain.color, RED);
    assert_eq!(plain.width, Length::Px(20.0));
    assert_eq!((plain.order, plain.z_index), (4, Some(5)));
    assert_eq!(plain.height, Length::Auto);
    assert_eq!(plain.margin, Sides::all(Length::ZERO));
    assert_eq!(plain.background_color, RED);
    assert_eq!(plain.var("--main"), Some("red"));
    assert_eq!(plain.var("--self"), None);
    assert_eq!(plain.var("--empty"), Some(""));
    let scoped = style(css, "html .scope .t");
    assert_eq!(scoped.color, BLUE);
    assert_eq!(scoped.border_color.top, RED);
    assert_eq!(
        style(
            ".a { --x: 1 } .b { --x: initial } .c { order: var(--x, 9) }",
            ".a .b .c"
        )
        .order,
        9
    );
    assert_eq!(
        style(".t { order: 3; order: var(--missing) }", ".t").order,
        0,
        "invalid at computed value time is unset"
    );
    assert_eq!(
        root("padding: env(safe-area-inset-top) env(nope, 3px)").padding.right,
        Length::Px(3.0)
    );
    let variables = compile(css).root_variables(&Env::default());
    assert_eq!(variables["--uses"], "red");
    assert!(!variables.contains_key("--a"));
}

#[test]
fn variables_do_not_explode() {
    let mut css = String::from(":root { --v0: xxxxxxxxxxxxxxxx;");
    for index in 1..60 {
        css += &format!("--v{index}: var(--v{0}) var(--v{0});", index - 1);
    }
    css += "}";
    assert!(style(&css, "html").var("--v59").is_none());
}

#[test]
fn wide_keywords() {
    let css = ".p { order: 4; color: red; font-size: 20px } .c { order: inherit; color: initial; font-size: unset;
        width: 3px; width: revert; border: 1px solid; border-color: initial }";
    let child = style(css, ".p .c");
    assert_eq!((child.order, child.color, child.font_size), (4, Rgba::BLACK, 20.0));
    assert_eq!(child.width, Length::Auto);
    let engine = Engine::compile(&[
        Sheet {
            css: "div { display: block; order: 1 }",
            origin: Origin::Base,
            ..Sheet::default()
        },
        Sheet {
            css: ".a { display: flex; order: 2 } .a.b { display: revert }",
            ..Sheet::default()
        },
    ]);
    let reverted = walk(&engine, &Env::default(), ".a.b", |_, style| {
        (style.display, style.order)
    });
    assert_eq!(reverted, (Display::Block, 2));
    let all = style(".a { order: 3; color: red } .a.b { all: unset; width: 1px }", ".a.b");
    assert_eq!((all.order, all.color, all.width), (0, Rgba::BLACK, Length::Px(1.0)));
}

#[test]
fn inheritance() {
    let css = ".p { color: red; font: italic 700 20px/1.5 'A B', serif; letter-spacing: 1px; text-align: center;
        text-transform: uppercase; white-space: nowrap; visibility: hidden; cursor: pointer; width: 5px;
        opacity: 0.5; line-height: 2em }";
    let child = style(css, ".p .c");
    assert_eq!(child.color, RED);
    assert_eq!((child.font_size, child.font_weight), (20.0, 700.0));
    assert_eq!(child.font_style, FontStyle::Italic);
    assert_eq!(&*child.font_family[0], "A B");
    assert_eq!(child.line_height, LineHeight::Px(40.0));
    assert_eq!(child.letter_spacing, 1.0);
    assert_eq!(child.text_align, TextAlign::Center);
    assert_eq!(child.text_transform, TextTransform::Uppercase);
    assert_eq!(child.white_space, WhiteSpace::NoWrap);
    assert_eq!(child.visibility, Visibility::Hidden);
    assert_eq!(child.cursor, Cursor::Pointer);
    assert_eq!((child.width, child.opacity), (Length::Auto, 1.0));
}

#[test]
fn units_and_math() {
    let css = "html { font-size: 10px } .p { font-size: 20px } .t { font-size: 1.5em; WIDTH }";
    let env = Env {
        width: 1000.0,
        height: 500.0,
        ..Env::default()
    };
    for (value, expected) in [
        ("5px", Length::Px(5.0)),
        ("0", Length::Px(0.0)),
        ("2em", Length::Px(60.0)),
        ("2rem", Length::Px(20.0)),
        ("50%", Length::Percent(50.0)),
        ("10vw", Length::Px(100.0)),
        ("10vh", Length::Px(50.0)),
        ("10dvh", Length::Px(50.0)),
        ("10vmin", Length::Px(50.0)),
        ("10vmax", Length::Px(100.0)),
        ("3pt", Length::Px(4.0)),
        ("2ch", Length::Px(30.0)),
        (
            "calc(100% - 20px)",
            Length::Calc {
                percent: 100.0,
                px: -20.0,
            },
        ),
        ("calc((1em + 2px) * 2 / 4)", Length::Px(16.0)),
        ("min(10px, 1em)", Length::Px(10.0)),
        ("max(10px, 1em)", Length::Px(30.0)),
        ("clamp(1px, 50vw, 300px)", Length::Px(300.0)),
        ("calc(-1 * var(--x, 4px))", Length::Px(-4.0)),
        ("fit-content", Length::FitContent),
        ("auto", Length::Auto),
    ] {
        let engine = compile(&css.replace("WIDTH", &format!("width: {value}")));
        let width = walk(&engine, &env, "html .p .t", |_, style| style.width);
        assert_eq!(width, expected, "{value}");
    }
    assert_eq!(root("font-size: 150%").font_size, 24.0);
}

#[test]
fn shorthands() {
    let px = Length::Px;
    let t = root("margin: 1px auto 3px; padding: 1px 2px 3px 4px; inset: 0 5px; gap: 1px 2px");
    assert_eq!(
        t.margin,
        Sides {
            top: px(1.0),
            right: Length::Auto,
            bottom: px(3.0),
            left: Length::Auto
        }
    );
    assert_eq!((t.padding.top, t.padding.left), (px(1.0), px(4.0)));
    assert_eq!((t.inset.bottom, t.inset.left), (px(0.0), px(5.0)));
    assert_eq!((t.row_gap, t.column_gap), (px(1.0), px(2.0)));

    let t = root("border: 2px solid red; border-left: none; border-radius: 1px 2px 3px / 9px; outline: thin dashed");
    assert_eq!((t.border_width.top, t.border_width.left), (2.0, 0.0));
    assert_eq!((t.border_color.top, t.border_style.bottom), (RED, LineStyle::Solid));
    assert_eq!(
        (t.border_radius.bottom_right, t.border_radius.bottom_left),
        (px(3.0), px(2.0))
    );
    assert_eq!((t.outline_width, t.outline_style), (1.0, LineStyle::Dashed));

    for (value, grow, shrink, basis) in [
        ("1", 1.0, 1.0, Length::Percent(0.0)),
        ("none", 0.0, 0.0, Length::Auto),
        ("auto", 1.0, 1.0, Length::Auto),
        ("0 0 10px", 0.0, 0.0, px(10.0)),
        ("1 1 0", 1.0, 1.0, px(0.0)),
        ("2 25%", 2.0, 1.0, Length::Percent(25.0)),
        ("0 auto", 0.0, 1.0, Length::Auto),
    ] {
        let t = root(&format!("flex: {value}"));
        assert_eq!(
            (t.flex_grow, t.flex_shrink, t.flex_basis),
            (grow, shrink, basis),
            "{value}"
        );
    }

    let t = root("overflow: hidden auto; place-items: center start; flex-flow: column wrap");
    assert_eq!((t.overflow_x, t.overflow_y), (Overflow::Hidden, Overflow::Auto));
    assert_eq!((t.align_items, t.justify_items), (Align::Center, Align::Start));
    assert_eq!((t.flex_direction, t.flex_wrap), (FlexDirection::Column, FlexWrap::Wrap));
    assert_eq!(root("overflow-y: auto").overflow_x, Overflow::Auto);

    let t = root("text-decoration: underline wavy red 2px");
    assert!(t.text_decoration.underline);
    assert_eq!(t.text_decoration_color, RED);
}

#[test]
fn logical_and_vendor_properties() {
    let px = Length::Px;
    let t = root(
        "margin-inline: 1px 2px; padding-inline-start: 3px; inset-block-end: 4px; border-inline-end-width: 5px;
        border-inline-end-style: solid; inline-size: 6px; border-start-start-radius: 7px; -webkit-box-shadow: 0 0 1px red;
        -webkit-line-clamp: 3; -webkit-transform: scale(2)",
    );
    assert_eq!((t.margin.left, t.margin.right), (px(1.0), px(2.0)));
    assert_eq!((t.padding.left, t.inset.bottom), (px(3.0), px(4.0)));
    assert_eq!((t.border_width.right, t.width), (5.0, px(6.0)));
    assert_eq!(t.border_radius.top_left, px(7.0));
    assert_eq!((t.box_shadow.len(), t.line_clamp), (1, Some(3)));
    assert_eq!(t.transform, [TransformFunction::Scale(2.0, 2.0)]);
}

#[test]
fn backgrounds() {
    let engine = Engine::compile(&[Sheet {
        css: ".t { background: linear-gradient(to right, red, blue 50%) no-repeat, url(a.png) center / cover, #f00 }
            .u { background: url('b.png') 10px bottom / 50% auto repeat-x; background-color: currentColor; color: blue }
            .v { background: radial-gradient(circle at top left, red 10%, transparent) }
            .w { background: url(x.png); background: none }
            .y { background-position: right 10px bottom 20%; background-image: url(x.png) }",
        base_url: Some("https://x.dev/t/main.css"),
        ..Sheet::default()
    }]);
    let get = |path: &str| walk(&engine, &Env::default(), path, |_, style| style);
    let t = get(".t");
    assert_eq!(t.background_color, RED);
    let layers: Vec<_> = t.background_layers().collect();
    assert_eq!(layers.len(), 2);
    let Image::LinearGradient { angle, stops, .. } = layers[0].image else {
        panic!();
    };
    assert_eq!(angle.degrees(1.0, 1.0), 90.0);
    assert_eq!((stops[0].color, stops[1].position), (RED, Some(Length::Percent(50.0))));
    assert_eq!(layers[0].repeat.x, Repeat::NoRepeat);
    assert_eq!(*layers[1].image, Image::Url("https://x.dev/t/a.png".into()));
    assert_eq!(layers[1].size, BackgroundSize::Cover);
    assert_eq!(layers[1].position.x, Length::Percent(50.0));
    let u = get(".u");
    assert_eq!(u.background_color, BLUE);
    let layer = u.background_layers().next().unwrap();
    assert_eq!(
        (layer.position.x, layer.position.y),
        (Length::Px(10.0), Length::Percent(100.0))
    );
    assert_eq!(layer.size, BackgroundSize::Size(Length::Percent(50.0), Length::Auto));
    assert_eq!((layer.repeat.x, layer.repeat.y), (Repeat::Repeat, Repeat::NoRepeat));
    let v = get(".v");
    let Image::RadialGradient { circle, center, .. } = v.background_layers().next().unwrap().image else {
        panic!();
    };
    assert!(circle);
    assert_eq!((center.x, center.y), (Length::ZERO, Length::ZERO));
    assert_eq!(get(".w").background_layers().count(), 0);
    let y = get(".y").background_layers().next().unwrap().position;
    assert_eq!(
        y.x,
        Length::Calc {
            percent: 100.0,
            px: -10.0
        }
    );
    assert_eq!(y.y, Length::Percent(80.0));
}

#[test]
fn grids() {
    let t = root(
        "display: grid; grid-template-columns: [a] repeat(auto-fill, minmax(100px, 1fr)) 2fr; grid-column: 1 / -1;
        grid-row: span 2; grid-template-rows: auto fit-content(10px)",
    );
    assert_eq!(t.display, Display::Grid);
    assert_eq!(
        t.grid_template_columns,
        [
            Track::Repeat(
                RepeatCount::AutoFill,
                vec![TrackSize::MinMax(
                    TrackBreadth::Length(Length::Px(100.0)),
                    TrackBreadth::Fr(1.0)
                )]
            ),
            Track::Size(TrackSize::Breadth(TrackBreadth::Fr(2.0))),
        ]
    );
    assert_eq!(t.grid_template_rows.len(), 2);
    assert_eq!(
        t.grid_column,
        GridPlacement {
            start: GridLine::Line(1),
            end: GridLine::Line(-1)
        }
    );
    assert_eq!(t.grid_row.start, GridLine::Span(2));
    let t = root("grid-template: auto 1fr / 10px 20px 30px; grid-area: 1 / 2 / 3 / 4");
    assert_eq!((t.grid_template_rows.len(), t.grid_template_columns.len()), (2, 3));
    assert_eq!(
        (t.grid_row.end, t.grid_column.end),
        (GridLine::Line(3), GridLine::Line(4))
    );
}

#[test]
fn effects() {
    let t = root(
        "color: blue; box-shadow: inset 0 1px 2px 3px red, 1px 1px; filter: blur(4px) brightness(50%) saturate(2);
        text-shadow: 1px 2px 3px red, 0 0 red; opacity: 50%",
    );
    assert_eq!(t.box_shadow.len(), 2);
    assert!(t.box_shadow[0].inset);
    assert_eq!((t.box_shadow[0].spread, t.box_shadow[0].color), (3.0, RED));
    assert_eq!(t.box_shadow[1].color, BLUE);
    assert_eq!(
        t.effects.filter,
        [
            FilterFunction::Blur(4.0),
            FilterFunction::Brightness(0.5),
            FilterFunction::Saturate(2.0)
        ]
    );
    assert_eq!((t.text_shadow.len(), t.text_shadow[0].blur), (2, 3.0));
    assert_eq!(t.opacity, 0.5);
}

#[test]
fn transforms() {
    let t = root(
        "transform: translate(-50%, 10px) scale(1.1) rotate(0.25turn); translate: 1px 2%; scale: 2; rotate: 45deg",
    );
    assert_eq!(
        t.transform,
        [
            TransformFunction::Translate(Length::Percent(-50.0), Length::Px(10.0)),
            TransformFunction::Scale(1.1, 1.1),
            TransformFunction::Rotate(90.0),
        ]
    );
    assert_eq!((t.translate.x, t.translate.y), (Length::Px(1.0), Length::Percent(2.0)));
    assert_eq!((t.scale, t.rotate), ((2.0, 2.0), 45.0));
    let t = root("transform: translate3d(1px, 2px, 0) scale3d(2, 3, 1) translateX(5px); transform-origin: top left");
    assert_eq!(
        t.transform,
        [
            TransformFunction::Translate(Length::Px(1.0), Length::Px(2.0)),
            TransformFunction::Scale(2.0, 3.0),
            TransformFunction::Translate(Length::Px(5.0), Length::ZERO),
        ]
    );
    assert_eq!(t.transform_origin.x, Length::ZERO);
    let t = root("transform: skewX(10deg) matrix(1, 0, 0, 1, 5, 6) translateZ(0)");
    assert_eq!(
        t.transform,
        [
            TransformFunction::Skew(10.0, 0.0),
            TransformFunction::Matrix([1.0, 0.0, 0.0, 1.0, 5.0, 6.0])
        ]
    );
    assert!(root("transform: rotateX(10deg)").transform.is_empty());
    let t = root("transform-origin: center left");
    assert_eq!(
        (t.transform_origin.x, t.transform_origin.y),
        (Length::ZERO, Length::Percent(50.0))
    );
}

#[test]
fn transitions() {
    let t = root("transition: opacity 200ms ease-in 1s, transform .5s cubic-bezier(0, 0, 0.2, 1)");
    let list = t.transitions();
    assert_eq!(list.len(), 2);
    assert_eq!(
        (&*list[0].property, list[0].duration, list[0].delay),
        ("opacity", 0.2, 1.0)
    );
    assert_eq!(list[1].timing, Timing::CubicBezier(0.0, 0.0, 0.2, 1.0));
    assert!(root("transition: none").transitions().is_empty());
    let list = root("transition-property: color, width; transition-duration: 1s").transitions();
    assert_eq!((list.len(), list[1].duration), (2, 1.0));
}

#[test]
fn pseudo_elements() {
    let engine = compile(
        r#".a { color: red } .a::before { content: "\e88a"; width: 3px } .a:after { content: attr(data-x) "!" }
        .b::before { color: red } .c::before { content: url(x.png) } .a:hover::before { content: none }
        .d::after { content: "" }"#,
    );
    let text = |path: &str, part: PseudoElement| walk(&engine, &Env::default(), path, |walker, _| walker.pseudo(part));
    let before = text(".a", PseudoElement::Before).unwrap();
    assert_eq!(before.content, Content::Text("\u{e88a}".into()));
    assert_eq!((before.width, before.color), (Length::Px(3.0), RED));
    let after = text(".a[data-x=hi]", PseudoElement::After).unwrap();
    assert_eq!(after.content, Content::Text("hi!".into()));
    assert!(text(".b", PseudoElement::Before).is_none());
    assert!(text(".a:hover", PseudoElement::Before).is_none());
    let image = text(".c", PseudoElement::Before).unwrap();
    assert_eq!(image.content, Content::Image("x.png".into()));
    let empty = text(".d", PseudoElement::After).unwrap();
    assert_eq!(empty.content, Content::Text("".into()));
}

#[test]
fn colors() {
    for (text, expected) in [
        ("#f00", [255, 0, 0, 255]),
        ("#ff000080", [255, 0, 0, 128]),
        ("rebeccapurple", [102, 51, 153, 255]),
        ("transparent", [0, 0, 0, 0]),
        ("rgb(1, 2, 3)", [1, 2, 3, 255]),
        ("rgba(100%, 0%, 0%, 50%)", [255, 0, 0, 128]),
        ("rgb(255 0 0 / 0.5)", [255, 0, 0, 128]),
        ("hsl(120, 100%, 50%)", [0, 255, 0, 255]),
        ("hsl(120deg 100% 50% / 50%)", [0, 255, 0, 128]),
        ("hwb(0 0% 0%)", [255, 0, 0, 255]),
        ("oklch(0.62796 0.25768 29.234)", [255, 0, 0, 255]),
        ("oklab(1 0 0)", [255, 255, 255, 255]),
        ("lab(100% 0 0)", [255, 255, 255, 255]),
        ("lch(0% 0 0)", [0, 0, 0, 255]),
        ("color-mix(in srgb, red, blue)", [128, 0, 128, 255]),
        ("color-mix(in srgb, red 25%, blue)", [64, 0, 191, 255]),
        ("color-mix(in srgb, red 50%, transparent)", [255, 0, 0, 128]),
        ("rgb(from red r g b / 0.5)", [255, 0, 0, 128]),
    ] {
        assert_eq!(color(text), expected, "{text}");
    }
    assert!(Rgba::parse("rgb(1, 2)").is_none());
    let t = root("color: blue; background: color-mix(in srgb, currentColor 50%, transparent)");
    assert_eq!(t.background_color, Rgba::new(0.0, 0.0, 1.0, 0.5));
}

#[test]
fn hover_check() {
    let engine = compile(".card:hover .x { order: 1 } .y { order: 2 } #z:not(:hover) { order: 3 }");
    let uses = |text: &str| Spec::parse(text).with(None, |info| engine.uses_hover_on(info));
    assert!(uses(".card"));
    assert!(uses("#z"));
    assert!(!uses(".y"));
    assert!(!uses(".x"));
}

#[test]
fn cache_tracks_observable_changes() {
    let css = ".row > .card { order: 1 } .card:hover { order: 2 } .card:nth-child(2) { z-index: 1 }
        .card[data-on='1'] { opacity: 0.5 } .sel + .card { width: 1px } .sel ~ .card { height: 1px }
        .card::before { content: attr(data-label) }";
    let engine = compile(css);
    let env = Env::default();
    let mut cache = StyleCache::default();
    let mut row = |cards: &[&str]| {
        let mut walker = Walker::new(&engine, &env, &mut cache);
        let mut styles = Vec::new();
        Spec::parse(".row").with(None, |info| walker.enter(info, SiblingInfo::ONLY));
        for (index, card) in cards.iter().enumerate() {
            let style = Spec::parse(card).with(None, |info| walker.enter(info, SiblingInfo::new(index, cards.len())));
            styles.push((style, walker.pseudo(PseudoElement::Before)));
            walker.leave();
        }
        styles
    };
    let first = row(&[".card", ".card", ".card", ".card[data-id=9]"]);
    assert_eq!(first[1].0.z_index, Some(1));
    let second = row(&[
        ".card:hover",
        ".card",
        ".card.sel",
        ".card",
        ".card",
        ".card[data-on=1][data-label=q]",
    ]);
    assert_eq!((second[0].0.order, second[1].0.order), (2, 1));
    let sizes: Vec<_> = second.iter().map(|(style, _)| (style.width, style.height)).collect();
    assert_eq!(sizes[2], (Length::Auto, Length::Auto));
    assert_eq!(sizes[3], (Length::Px(1.0), Length::Px(1.0)));
    assert_eq!(sizes[4], (Length::Auto, Length::Px(1.0)));
    assert_eq!(second[5].0.opacity, 0.5);
    let label = second[5].1.as_ref().unwrap();
    assert_eq!(label.content, Content::Text("q".into()));
}

#[test]
fn equal_elements_share_styles() {
    let engine = compile(".card { order: 1 } .card[data-on='1'] { order: 2 } .card:nth-child(2) { order: 3 }");
    let env = Env::default();
    let mut cache = StyleCache::default();
    let mut walker = Walker::new(&engine, &env, &mut cache);
    Spec::parse(".row").with(None, |info| walker.enter(info, SiblingInfo::ONLY));
    let cards = [".card", ".card", ".card.unknown[data-id=9]", ".card[data-on=2]"];
    let styles: Vec<_> = (0..4)
        .map(|index| {
            let style =
                Spec::parse(cards[index]).with(None, |info| walker.enter(info, SiblingInfo::new(index, cards.len())));
            walker.leave();
            style
        })
        .collect();
    assert_eq!(styles[1].order, 3);
    assert!(Arc::ptr_eq(&styles[0], &styles[2]));
    assert!(Arc::ptr_eq(&styles[0], &styles[3]));
}

#[test]
fn cache_follows_the_environment() {
    let engine = compile("@media (min-width: 500px) { .a { order: 1 } } .a { width: 10vw }");
    let mut cache = StyleCache::default();
    let mut at = |width: f32| {
        let env = Env {
            width,
            ..Env::default()
        };
        let mut walker = Walker::new(&engine, &env, &mut cache);
        let style = Spec::parse(".a").with(None, |info| walker.enter(info, SiblingInfo::ONLY));
        (style.order, style.width)
    };
    assert_eq!(at(1000.0), (1, Length::Px(100.0)));
    assert_eq!(at(400.0), (0, Length::Px(40.0)));
}

#[test]
fn diagnostics_have_lines() {
    let found = diagnostics(".a {\n  color: red;\n  colr: red;\n  width: 5bananas;\n}\n.b:nope(x) { color: red }\n");
    let lines: Vec<_> = found.iter().map(|item| (item.line, item.kind)).collect();
    assert_eq!(
        lines,
        [
            (3, DiagnosticKind::Property),
            (4, DiagnosticKind::Value),
            (6, DiagnosticKind::Selector)
        ]
    );
    assert_eq!(found[0].message, "Unsupported property colr");
    let found = diagnostics("@keyframes a { from { colr: red } 200% { color: red } to { color: 5px } }");
    let kinds: Vec<_> = found.iter().map(|item| item.kind).collect();
    assert_eq!(
        kinds,
        [DiagnosticKind::Property, DiagnosticKind::Value, DiagnosticKind::Syntax]
    );
    assert!(diagnostics(".a { &:hover { color: red } a:hover { color: var(--x) } }").is_empty());
}

#[test]
fn broken_input_never_panics() {
    let css = r#"@import url("x.css") screen; :root{--a:calc(1px + var(--b,2px));--b:"\"}"}
        .a>.b~.c+.d:not(.x,:is(.y .z))::before{content:"\e88a" attr(data-x);color:rgb(from red r g b/.5)}
        .t{background:url(a.png) center/cover,linear-gradient(45deg,red 0%,color-mix(in oklab,red,blue 20%));
        grid-template-columns:repeat(auto-fill,minmax(1px,1fr));transition:all .2s cubic-bezier(0,0,.2,1);
        transform:translate(-50%,calc(1px*2)) rotate(3deg);width:var(--a);margin:var(--b) env(x,3px);
        &:hover{color:red;@media (400px<=width<=900px){color:blue}}}
        @supports (display:grid) and (not (x:y)){@layer a{.é{color:#abcdef80}}}
        @font-face{font-family:x;src:url(a.woff2) format("woff2");unicode-range:U+0-7F}
        .t{animation:p 1s steps(2,end) infinite;backdrop-filter:blur(1px) drop-shadow(0 0 1px red);
        clip-path:polygon(evenodd,0 0,1px 100%);mask:url(m.png) 0 0/1px no-repeat intersect;
        background:repeating-conic-gradient(from 3deg at 0 0,red 0 10%,30%,blue 20deg)}
        @keyframes p{0%,50%{color:var(--a);transform:skew(1deg)}to{opacity:0}}"#;
    let ends = css.char_indices().map(|(index, _)| index).chain([css.len()]);
    for end in ends {
        for text in [&css[..end], &css[end..]] {
            let engine = compile(text);
            walk(&engine, &Env::default(), "html .t:hover .a .b", |walker, _| {
                walker.pseudo(PseudoElement::Before);
            });
            if let Some(keyframes) = engine.keyframes("p", &Env::default()) {
                keyframes.sample(0.3, Timing::EASE, &ComputedStyle::default(), &Env::default());
            }
            diagnostics(text);
        }
    }
    for open in [
        "(",
        "[",
        "{",
        "calc(",
        ":not(",
        "a{",
        "var(--a,",
        "color-mix(in srgb,",
        "@media (",
        "@media all{",
    ] {
        let deep = open.repeat(3000);
        for text in [
            deep.clone(),
            format!(".t{{color:{deep}"),
            format!(".t{{--a:{deep};width:var(--a)}}"),
        ] {
            style(&text, "html .t");
        }
        Selector::parse(&deep);
        Rgba::parse(&deep);
    }
}

#[test]
fn filter_lists() {
    let t = root(
        "color: blue; -webkit-backdrop-filter: blur(1em) hue-rotate(0.5turn) invert() opacity(150%);
        filter: drop-shadow(1px 2px 3px) grayscale(0.2) blur()",
    );
    assert_eq!(
        t.effects.backdrop_filter,
        [
            FilterFunction::Blur(16.0),
            FilterFunction::HueRotate(180.0),
            FilterFunction::Invert(1.0),
            FilterFunction::Opacity(1.0),
        ]
    );
    let [FilterFunction::DropShadow(shadow), gray, blur] = t.effects.filter[..] else {
        panic!();
    };
    assert_eq!((shadow.x, shadow.y, shadow.blur, shadow.color), (1.0, 2.0, 3.0, BLUE));
    assert_eq!(
        (gray, blur),
        (FilterFunction::Grayscale(0.2), FilterFunction::Blur(0.0))
    );
    let t = root("filter: blur(2px); filter: url(#x)");
    assert_eq!(t.effects.filter, [FilterFunction::Blur(2.0)]);
    assert!(root("filter: blur(2px); filter: none").effects.filter.is_empty());
}

#[test]
fn gradients() {
    let t = root(
        "background: repeating-conic-gradient(from 90deg at 25% 10px, red 0 10%, blue 180deg),
        linear-gradient(red, 25%, blue), repeating-radial-gradient(red, blue 5px)",
    );
    let stop = |color, position: Option<f32>| ColorStop {
        color,
        position: position.map(Length::Percent),
    };
    let layers: Vec<_> = t.background_layers().map(|layer| layer.image).collect();
    assert_eq!(
        *layers[0],
        Image::ConicGradient {
            from: 90.0,
            center: Point {
                x: Length::Percent(25.0),
                y: Length::Px(10.0)
            },
            stops: vec![stop(RED, Some(0.0)), stop(RED, Some(10.0)), stop(BLUE, Some(50.0))],
            repeating: true,
        }
    );
    let Image::LinearGradient { stops, repeating, .. } = layers[1] else {
        panic!();
    };
    assert_eq!(
        *stops,
        [
            stop(RED, None),
            stop(Rgba::new(0.5, 0.0, 0.5, 1.0), Some(25.0)),
            stop(BLUE, None)
        ]
    );
    assert!(!repeating);
    assert!(matches!(layers[2], Image::RadialGradient { repeating: true, .. }));
    for broken in ["30%, red", "red, 30%", "red, 10%, 20%, blue"] {
        let t = root(&format!("background-image: linear-gradient({broken})"));
        assert_eq!(t.background_layers().count(), 0, "{broken}");
    }
}

#[test]
fn masks() {
    let t = root(
        "-webkit-mask: linear-gradient(red, transparent) center / 50% no-repeat, url(m.svg) source-in;
        background-color: red",
    );
    let layers: Vec<_> = t.mask_layers().collect();
    assert_eq!(layers.len(), 2);
    assert!(matches!(layers[0].image, Image::LinearGradient { .. }));
    assert_eq!(
        layers[0].size,
        BackgroundSize::Size(Length::Percent(50.0), Length::Auto)
    );
    assert_eq!(
        (layers[0].position.x, layers[0].repeat.x),
        (Length::Percent(50.0), Repeat::NoRepeat)
    );
    assert_eq!(*layers[1].image, Image::Url("m.svg".into()));
    assert_eq!(layers[1].composite, MaskComposite::Intersect);
    assert_eq!(t.background_color, RED);
    let t =
        root("mask-image: url(a.png), url(b.png); mask-size: contain; mask-position: 1px 2px; mask-repeat: repeat-y");
    let layer = t.mask_layers().nth(1).unwrap();
    assert_eq!(
        (layer.size, layer.position.y),
        (BackgroundSize::Contain, Length::Px(2.0))
    );
    assert_eq!((layer.repeat.x, layer.repeat.y), (Repeat::NoRepeat, Repeat::Repeat));
    assert_eq!(root("mask: url(a.png); mask: none").mask_layers().count(), 0);
    assert_eq!(root("mask: url(a.png) red").mask_layers().count(), 0);
}

#[test]
fn clip_paths_and_blending() {
    let px = Length::Px;
    let clip = |value: &str| root(&format!("clip-path: {value}")).effects.clip_path.clone();
    assert_eq!(
        clip("inset(1px 2px round 3px 4px)"),
        ClipPath::Inset {
            sides: Sides {
                top: px(1.0),
                right: px(2.0),
                bottom: px(1.0),
                left: px(2.0)
            },
            radius: Corners {
                top_left: px(3.0),
                top_right: px(4.0),
                bottom_right: px(3.0),
                bottom_left: px(4.0)
            },
        }
    );
    let center = Point {
        x: Length::Percent(50.0),
        y: Length::Percent(50.0),
    };
    assert_eq!(
        clip("circle()"),
        ClipPath::Circle {
            radius: ShapeRadius::ClosestSide,
            center
        }
    );
    assert_eq!(
        clip("ellipse(10px farthest-side at 1px 2px)"),
        ClipPath::Ellipse {
            x: ShapeRadius::Length(px(10.0)),
            y: ShapeRadius::FarthestSide,
            center: Point { x: px(1.0), y: px(2.0) },
        }
    );
    let ClipPath::Polygon { even_odd, points } = clip("polygon(evenodd, 0 0, 100% 0, 50% calc(100% - 1px))") else {
        panic!();
    };
    assert_eq!((even_odd, points.len(), points[1].x), (true, 3, Length::Percent(100.0)));
    for broken in [
        "none",
        "polygon()",
        "circle(1px 2px)",
        "inset()",
        "ellipse(1px)",
        "url(#x)",
    ] {
        assert_eq!(clip(broken), ClipPath::None, "{broken}");
    }
    assert_eq!(
        root("mix-blend-mode: color-dodge").effects.mix_blend_mode,
        BlendMode::ColorDodge
    );
}

#[test]
fn animation_properties() {
    let t = root("animation: 2s ease-in 100ms infinite alternate both paused Spin, fade 1s steps(3, start), none");
    let list: Vec<_> = t.animations().collect();
    assert_eq!(
        list[0],
        Animation {
            name: "Spin".into(),
            duration: 2.0,
            delay: 0.1,
            timing: Timing::CubicBezier(0.42, 0.0, 1.0, 1.0),
            iterations: f32::INFINITY,
            direction: AnimationDirection::Alternate,
            fill: AnimationFill::Both,
            play_state: AnimationPlayState::Paused,
        }
    );
    assert_eq!((list.len(), &*list[1].name, list[1].iterations), (2, "fade", 1.0));
    assert_eq!(list[1].timing, Timing::Steps { count: 3, start: true });
    let t = root("animation-name: a, b; animation-duration: 3s; animation-iteration-count: 2.5");
    let last = t.animations().last().unwrap();
    assert_eq!((last.duration, last.iterations), (3.0, 2.5));
    for none in ["none", "auto ease 0s 1 normal none running none"] {
        assert_eq!(
            root(&format!("animation: x 1s; animation: {none}"))
                .animations()
                .count(),
            0
        );
    }
}

#[test]
fn easing() {
    let ease = Timing::EASE;
    assert_eq!(
        (ease.ease(0.0), ease.ease(1.0), Timing::Linear.ease(0.3)),
        (0.0, 1.0, 0.3)
    );
    assert!((ease.ease(0.5) - 0.8024).abs() < 0.001);
    let steps = |start| Timing::Steps { count: 4, start }.ease(0.3);
    assert_eq!((steps(false), steps(true)), (0.25, 0.5));
}

#[test]
fn keyframe_lookup() {
    let engine = Engine::compile(&[
        Sheet {
            css: "@keyframes a { to { order: 1 } } @keyframes a { 0%, 50% { order: 2 } from { z-index: 1 } }
                @media (max-width: 10px) { @keyframes a { to { order: 3 } } @keyframes b { to { order: 3 } } }
                @-webkit-keyframes 'c d' { to { order: 4 } }",
            ..Sheet::default()
        },
        Sheet {
            css: "@keyframes a { to { order: 9 } } @keyframes base { to { order: 9 } }",
            origin: Origin::Base,
            ..Sheet::default()
        },
    ]);
    let env = Env::default();
    let offsets = |name: &str| {
        engine
            .keyframes(name, &env)
            .map(|found| found.offsets().collect::<Vec<_>>())
    };
    assert_eq!(offsets("a"), Some(vec![0.0, 0.5]));
    assert_eq!(offsets("b"), None);
    assert_eq!((offsets("c d"), offsets("base")), (Some(vec![1.0]), Some(vec![1.0])));
    let narrow = Env { width: 5.0, ..env };
    assert!(engine.keyframes("b", &narrow).is_some());
}

#[test]
fn keyframe_sampling() {
    let css = "html { --end: 40px } .t { font-size: 10px; width: 20px; opacity: 0.8; color: red }
        @keyframes k {
            from { width: 0; background-color: transparent; filter: blur(10px); opacity: 1 }
            50% { width: 100px; animation-timing-function: linear }
            to { width: var(--end); background-color: red; transform: translate(50%, 2em) rotate(90deg);
                filter: blur(0) brightness(3); box-shadow: 0 0 8px blue; visibility: hidden; color: blue !important }
        }";
    let engine = compile(css);
    let env = Env::default();
    let base = walk(&engine, &env, "html .t", |_, style| style);
    let at = |progress: f32| {
        let keyframes = engine.keyframes("k", &env).unwrap();
        keyframes.sample(progress, Timing::Linear, &base, &env)
    };
    let start = at(0.0);
    assert_eq!((start.width, start.opacity), (Length::ZERO, 1.0));
    assert!(matches!(start.background_color, Rgba { a: 0.0, .. }));
    assert_eq!(at(0.25).width, Length::Px(50.0));
    let half = at(0.5);
    assert_eq!(half.width, Length::Px(100.0));
    assert_eq!(half.background_color, Rgba::new(1.0, 0.0, 0.0, 0.5));
    assert!((half.opacity - 0.9).abs() < 0.0001);
    assert_eq!(
        half.transform,
        [
            TransformFunction::Translate(Length::Percent(25.0), Length::Px(10.0)),
            TransformFunction::Rotate(45.0)
        ]
    );
    assert_eq!(
        half.effects.filter,
        [FilterFunction::Blur(5.0), FilterFunction::Brightness(2.0)]
    );
    assert_eq!((half.box_shadow[0].blur, half.box_shadow[0].color.a), (4.0, 0.5));
    assert_eq!((half.visibility, half.color), (Visibility::Visible, RED));
    assert_eq!(at(0.75).width, Length::Px(70.0));
    let end = at(1.0);
    assert_eq!((end.width, end.visibility), (Length::Px(40.0), Visibility::Hidden));
    assert!((end.opacity - 0.8).abs() < 0.0001);
}
