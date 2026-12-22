use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use jfc_css::{DiagnosticKind, Engine, Sheet, diagnostics};

fn collect(directory: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            collect(&path, files)?;
        } else if kind.is_file() && path.extension().is_some_and(|extension| extension == "css") {
            files.push(path);
        }
    }
    Ok(())
}

const EFFECTS: [&str; 10] = [
    "filter",
    "backdrop-filter",
    "mask",
    "clip-path",
    "mix-blend-mode",
    "text-shadow",
    "transform",
    "animation",
    "transition",
    "gradient",
];

fn effect(declaration: &str) -> Option<usize> {
    let (name, value) = declaration.split_once(':')?;
    let name = name.trim().to_ascii_lowercase();
    let name = name.trim_start_matches("-webkit-");
    let group = |group: &str| {
        name.strip_prefix(group)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    };
    EFFECTS
        .iter()
        .position(|effect| group(effect))
        .or_else(|| (name.starts_with("background") && value.contains("gradient(")).then_some(EFFECTS.len() - 1))
}

fn main() -> std::io::Result<()> {
    let root = std::env::args().nth(1).expect("usage: survey <directory>");
    let mut common: HashMap<(DiagnosticKind, String), usize> = HashMap::new();
    let mut totals = [0; 7];
    let mut effects = [(0, 0); EFFECTS.len()];
    let mut keyframes = 0;
    println!(
        "{:<40} {:>5} {:>8} {:>9} {:>9} {:>9} {:>8} {:>7}",
        "repo", "files", "rules", "selectors", "dropped", "property", "value", "other"
    );
    let mut repos: Vec<PathBuf> = fs::read_dir(&root)?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_dir())
        .collect();
    repos.sort();
    for repo in repos {
        let mut files = Vec::new();
        collect(&repo, &mut files)?;
        let mut row = [files.len(), 0, 0, 0, 0, 0, 0];
        for file in files {
            let css = String::from_utf8_lossy(&fs::read(&file)?).into_owned();
            let engine = Engine::compile(&[Sheet {
                css: &css,
                ..Sheet::default()
            }]);
            row[1] += engine.rule_count();
            row[2] += engine.selector_count();
            keyframes += css.matches("@keyframes ").count() + css.matches("@-webkit-keyframes ").count();
            let mut plain = String::new();
            for (index, part) in css.split("/*").enumerate() {
                plain += if index == 0 {
                    part
                } else {
                    part.split_once("*/").map_or("", |(_, rest)| rest)
                };
            }
            for index in plain.split(['{', '}', ';']).filter_map(effect) {
                effects[index].0 += 1;
            }
            for diagnostic in diagnostics(&css) {
                if matches!(diagnostic.kind, DiagnosticKind::Property | DiagnosticKind::Value)
                    && let Some(index) = effect(&diagnostic.source)
                {
                    effects[index].1 += 1;
                }
                let column = match diagnostic.kind {
                    DiagnosticKind::Selector => 3,
                    DiagnosticKind::Property => 4,
                    DiagnosticKind::Value => 5,
                    DiagnosticKind::AtRule | DiagnosticKind::Syntax => 6,
                };
                row[column] += 1;
                let source: String = diagnostic.source.split_whitespace().collect::<Vec<_>>().join(" ");
                *common.entry((diagnostic.kind, source)).or_default() += 1;
            }
        }
        let name = repo.file_name().unwrap_or_default().to_string_lossy();
        println!(
            "{name:<40} {:>5} {:>8} {:>9} {:>9} {:>9} {:>8} {:>7}",
            row[0], row[1], row[2], row[3], row[4], row[5], row[6]
        );
        for (total, count) in totals.iter_mut().zip(row) {
            *total += count;
        }
    }
    println!(
        "{:<40} {:>5} {:>8} {:>9} {:>9} {:>9} {:>8} {:>7}",
        "total", totals[0], totals[1], totals[2], totals[3], totals[4], totals[5], totals[6]
    );
    println!("\n{:<18} {:>8} {:>8}", "effect", "declared", "rejected");
    for (name, (declared, rejected)) in EFFECTS.iter().zip(effects) {
        println!("{name:<18} {declared:>8} {rejected:>8}");
    }
    println!("{:<18} {keyframes:>8}", "@keyframes");
    for kind in [
        DiagnosticKind::Selector,
        DiagnosticKind::Property,
        DiagnosticKind::Value,
        DiagnosticKind::AtRule,
        DiagnosticKind::Syntax,
    ] {
        let mut top: Vec<_> = common.iter().filter(|((found, _), _)| *found == kind).collect();
        top.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.1.cmp(&b.0.1)));
        println!("\n{kind:?}, {} distinct", top.len());
        for ((_, source), count) in top.into_iter().take(40) {
            println!("{count:>6} {}", source.chars().take(110).collect::<String>());
        }
    }
    Ok(())
}
