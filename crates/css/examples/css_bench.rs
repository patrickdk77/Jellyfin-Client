use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use jfc_css::{
    ComputedStyle, ElementInfo, Engine, Env, Outline, PseudoElement, Sheet, SiblingInfo, State, StyleCache, Timing,
    Walker,
};

struct Element {
    tag: &'static str,
    id: &'static str,
    classes: Vec<&'static str>,
    attributes: Vec<(&'static str, String)>,
    children: Vec<Element>,
}

fn element(tag: &'static str, classes: &'static str, children: Vec<Element>) -> Element {
    Element {
        tag,
        id: "",
        classes: classes.split_whitespace().collect(),
        attributes: Vec::new(),
        children,
    }
}

fn card(index: usize) -> Element {
    let button = |classes, icon| element("button", classes, vec![element("span", icon, Vec::new())]);
    let mut overlay = element(
        "div",
        "cardOverlayContainer itemAction",
        vec![
            element("a", "cardImageContainer", Vec::new()),
            button(
                "cardOverlayButton cardOverlayButton-hover itemAction paper-icon-button-light cardOverlayFab-primary",
                "material-icons cardOverlayButtonIcon cardOverlayButtonIcon-hover play_arrow",
            ),
            element(
                "div",
                "cardOverlayButton-br flex",
                vec![
                    button(
                        "cardOverlayButton cardOverlayButton-hover itemAction paper-icon-button-light emby-button",
                        "material-icons cardOverlayButtonIcon cardOverlayButtonIcon-hover check playstatebutton-icon-unplayed",
                    ),
                    button(
                        "cardOverlayButton cardOverlayButton-hover itemAction paper-icon-button-light emby-button",
                        "material-icons cardOverlayButtonIcon cardOverlayButtonIcon-hover favorite",
                    ),
                    button(
                        "cardOverlayButton cardOverlayButton-hover itemAction paper-icon-button-light",
                        "material-icons cardOverlayButtonIcon cardOverlayButtonIcon-hover more_vert",
                    ),
                ],
            ),
        ],
    );
    overlay.attributes.push(("data-action", "link".into()));
    let mut indicators = element(
        "div",
        "cardIndicators",
        vec![element("div", "countIndicator indicator unplayedIndicator", Vec::new())],
    );
    if index.is_multiple_of(3) {
        indicators.children.push(element(
            "div",
            "playedIndicator indicator",
            vec![element("span", "material-icons indicatorIcon check", Vec::new())],
        ));
    }
    let scalable = element(
        "div",
        "cardScalable",
        vec![
            element("div", "cardPadder cardPadder-overflowPortrait", Vec::new()),
            element(
                "a",
                "cardImageContainer coveredImage cardContent itemAction lazy blurhashed",
                vec![indicators],
            ),
            overlay,
        ],
    );
    let title = element("a", "itemAction textActionButton", Vec::new());
    let mut card = element(
        "div",
        "card overflowPortraitCard card-hoverable card-withuserdata",
        vec![element(
            "div",
            "cardBox cardBox-bottompadded",
            vec![
                scalable,
                element(
                    "div",
                    "cardText cardTextCentered cardText-first",
                    vec![element("bdi", "", vec![title])],
                ),
                element("div", "cardText cardTextCentered cardText-secondary", Vec::new()),
            ],
        )],
    );
    card.attributes = vec![
        ("data-index", index.to_string()),
        ("data-id", format!("{:032x}", index * 7919)),
        (
            "data-type",
            if index.is_multiple_of(2) { "Movie" } else { "Series" }.into(),
        ),
        ("data-isfolder", "false".into()),
    ];
    card
}

fn count(element: &Element) -> usize {
    1 + element.children.iter().map(count).sum::<usize>()
}

fn page(target: usize) -> Element {
    let mut sections = Vec::new();
    let mut elements = 0;
    let mut index = 0;
    while elements < target {
        let cards: Vec<_> = (index..index + 12).map(card).collect();
        index += 12;
        let title = element(
            "div",
            "sectionTitleContainer sectionTitleContainer-cards padded-left",
            vec![element("h2", "sectionTitle sectionTitle-cards", Vec::new())],
        );
        let items = element("div", "itemsContainer scrollSlider focuscontainer-x", cards);
        let scroller = element(
            "div",
            "padded-top-focusscale padded-bottom-focusscale emby-scroller",
            vec![items],
        );
        let section = element("div", "verticalSection emby-scroller-container", vec![title, scroller]);
        elements += count(&section);
        sections.push(section);
    }
    let mut home = element(
        "div",
        "page homePage libraryPage allLibraryPage backdropPage pageWithAbsoluteTabs withTabs mainAnimatedPage",
        vec![element(
            "div",
            "tabContent pageTabContent is-active",
            vec![element("div", "sections homeSectionsContainer", sections)],
        )],
    );
    home.id = "indexPage";
    let mut root = element("div", "skinBody mainAnimatedPages", vec![home]);
    root.id = "reactRoot";
    let header = element(
        "div",
        "skinHeader focuscontainer-x skinHeader-withBackground",
        vec![element("div", "flex headerTop", Vec::new())],
    );
    element(
        "html",
        "preload layout-desktop",
        vec![element("body", "force-scroll libraryDocument", vec![header, root])],
    )
}

fn with_info<R>(
    element: &Element,
    state: State,
    outline: Option<(&Arc<Outline>, usize)>,
    run: impl FnOnce(&ElementInfo<'_>) -> R,
) -> R {
    let mut attributes = [("", ""); 4];
    for (slot, (name, value)) in attributes.iter_mut().zip(&element.attributes) {
        *slot = (name, value);
    }
    run(&ElementInfo {
        tag: element.tag,
        id: element.id,
        classes: &element.classes,
        attributes: &attributes[..element.attributes.len()],
        state,
        outline,
    })
}

fn describe(outline: &mut Outline, parent: Option<usize>, element: &Element, siblings: SiblingInfo) {
    let index = with_info(element, State::default(), None, |info| {
        outline.push(parent, info, siblings)
    });
    for (position, child) in element.children.iter().enumerate() {
        let siblings = SiblingInfo::new(position, element.children.len());
        describe(outline, Some(index), child, siblings);
    }
}

fn style(
    walker: &mut Walker<'_>,
    element: &Element,
    siblings: SiblingInfo,
    outline: Option<&Arc<Outline>>,
    hovered: usize,
    next: &mut usize,
) -> f32 {
    let index = *next;
    *next += 1;
    let state = State {
        hover: index == hovered,
        ..State::default()
    };
    let computed = with_info(element, state, outline.map(|outline| (outline, index)), |info| {
        walker.enter(info, siblings)
    });
    let mut checksum = computed.opacity + computed.font_size;
    for part in [PseudoElement::Before, PseudoElement::After] {
        checksum += walker.pseudo(part).map_or(0.0, |style| style.opacity);
    }
    for (position, child) in element.children.iter().enumerate() {
        let siblings = SiblingInfo::new(position, element.children.len());
        checksum += style(walker, child, siblings, outline, hovered, next);
    }
    walker.leave();
    checksum
}

fn collect(directory: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "css") {
            files.push(path);
        }
    }
    Ok(())
}

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

fn main() -> io::Result<()> {
    let root = std::env::args().nth(1).expect("usage: bench <theme directory>");
    let mut files = Vec::new();
    collect(Path::new(&root), &mut files)?;
    files.sort();
    let mut css = String::new();
    for file in &files {
        css += &String::from_utf8_lossy(&fs::read(file)?);
        css.push('\n');
    }
    let sheet = Sheet {
        css: &css,
        ..Sheet::default()
    };
    let started = Instant::now();
    let engine = Engine::compile(&[sheet]);
    println!(
        "compile {:?}, {} files, {} bytes, {} rules, {} selectors",
        started.elapsed(),
        files.len(),
        css.len(),
        engine.rule_count(),
        engine.selector_count()
    );

    let page = page(2000);
    let elements = count(&page);
    let env = Env::default();
    let mut tree = Outline::default();
    describe(&mut tree, None, &page, SiblingInfo::ONLY);
    let tree = Arc::new(tree);
    for (label, outline) in [("without outline", None), ("with outline", Some(&tree))] {
        let run = |cache: &mut StyleCache, hovered: usize| {
            let started = Instant::now();
            let mut walker = Walker::new(&engine, &env, cache);
            let checksum = style(&mut walker, &page, SiblingInfo::ONLY, outline, hovered, &mut 0);
            std::hint::black_box(checksum);
            started.elapsed()
        };
        let cold = median((0..15).map(|_| run(&mut StyleCache::default(), usize::MAX)).collect());
        let mut cache = StyleCache::default();
        run(&mut cache, usize::MAX);
        let warm = median((0..300).map(|_| run(&mut cache, usize::MAX)).collect());
        let hover = median((0..100).map(|index| run(&mut cache, 20 + index * 15)).collect());
        println!("{label}, {elements} elements: cold {cold:?}, warm {warm:?}, new hover target {hover:?}");
    }

    let pulse = Engine::compile(&[Sheet {
        css: "@keyframes pulse { from { opacity: 0; transform: scale(0.9) } to { opacity: 1; filter: blur(2px) } }",
        ..Sheet::default()
    }]);
    let keyframes = pulse.keyframes("pulse", &env).expect("the rule was just compiled");
    let base = ComputedStyle::default();
    let started = Instant::now();
    for step in 0..10_000 {
        std::hint::black_box(keyframes.sample(step as f32 / 10_000.0, Timing::EASE, &base, &env));
    }
    println!(
        "keyframe sample {:?}, ComputedStyle {} bytes",
        started.elapsed() / 10_000,
        size_of::<ComputedStyle>()
    );
    Ok(())
}
