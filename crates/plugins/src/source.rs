use std::{
    fs,
    path::{Path, PathBuf},
};

use oxc_allocator::Allocator;
use oxc_codegen::Codegen;
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use oxc_transformer::{JsxOptions, JsxRuntime, TransformOptions, Transformer, TypeScriptOptions};
use sha2::{Digest, Sha256};

const SOURCE_LIMIT: u64 = 2 * 1024 * 1024;

pub fn resolve(root: &Path, base: &str, specifier: &str) -> Result<String, String> {
    let outside = || format!("\"{specifier}\" is outside the plugin folder");
    let mut parts: Vec<&str> = base.split('/').collect();
    parts.pop();
    for part in specifier.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or_else(outside)?;
            }
            part if part.contains(['\\', ':']) || part.contains(char::is_control) => return Err(outside()),
            part => parts.push(part),
        }
    }
    let path = parts.join("/");
    let stem = path.strip_suffix(".js").unwrap_or(&path);
    let found = [
        path.clone(),
        format!("{stem}.ts"),
        format!("{stem}.tsx"),
        format!("{path}.js"),
        format!("{path}.jsx"),
        format!("{path}/index.ts"),
        format!("{path}/index.tsx"),
        format!("{path}/index.js"),
    ]
    .into_iter()
    .find(|candidate| root.join(candidate).is_file())
    .ok_or_else(|| format!("Cannot find \"{specifier}\" in the plugin folder"))?;
    let real = root
        .join(found)
        .canonicalize()
        .map_err(|e| format!("Cannot open \"{specifier}\": {e}"))?;
    let inside = real.strip_prefix(root).map_err(|_| outside())?;
    Ok(inside.to_string_lossy().replace('\\', "/"))
}

pub fn read(root: &Path, name: &str, cache: Option<&PathBuf>) -> Result<String, String> {
    let path = root.join(name);
    let unreadable = |e| format!("Cannot read {name}: {e}");
    if fs::metadata(&path).map_err(unreadable)?.len() > SOURCE_LIMIT {
        return Err(format!("{name} is larger than 2 MiB"));
    }
    let code = fs::read_to_string(&path).map_err(unreadable)?;
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    if !matches!(extension, "ts" | "tsx" | "jsx") {
        return Ok(code);
    }
    let digest = Sha256::new()
        .chain_update(env!("CARGO_PKG_VERSION"))
        .chain_update(extension)
        .chain_update(&code);
    let cached = cache.map(|dir| dir.join(format!("{:x}.js", digest.finalize())));
    if let Some(output) = cached.as_ref().and_then(|path| fs::read_to_string(path).ok()) {
        return Ok(output);
    }

    let allocator = Allocator::default();
    let source_type = SourceType::from_extension(extension)
        .map_err(|e| e.to_string())?
        .with_module(true);
    let parsed = Parser::new(&allocator, &code, source_type).parse();
    let mut program = parsed.program;
    let semantic = SemanticBuilder::new()
        .with_excess_capacity(2.0)
        .with_enum_eval(true)
        .build(&program);
    let options = TransformOptions {
        typescript: TypeScriptOptions {
            jsx_pragma: "h".into(),
            jsx_pragma_frag: "h.Fragment".into(),
            ..TypeScriptOptions::default()
        },
        jsx: JsxOptions {
            jsx_plugin: true,
            runtime: JsxRuntime::Classic,
            pragma: Some("h".into()),
            pragma_frag: Some("h.Fragment".into()),
            ..JsxOptions::default()
        },
        ..TransformOptions::default()
    };
    let (scoping, semantic) = (semantic.semantic.into_scoping(), semantic.diagnostics);
    let transformed = Transformer::new(&allocator, &path, &options).build_with_scoping(scoping, &mut program);
    let problems: Vec<_> = [&parsed.diagnostics, &semantic, &transformed.diagnostics]
        .into_iter()
        .flat_map(|diagnostics| diagnostics.errors())
        .map(|error| {
            let offset = error.labels.first().map_or(0, |label| label.offset() as usize);
            let line = code.bytes().take(offset).filter(|byte| *byte == b'\n').count() + 1;
            format!("{name}:{line}: {}", error.message)
        })
        .collect();
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    let output = Codegen::new().build(&program).code;
    if let Some(path) = cached {
        let temporary = path.with_extension("tmp");
        let _ = fs::create_dir_all(path.with_file_name(""))
            .and_then(|()| fs::write(&temporary, &output))
            .and_then(|()| fs::rename(&temporary, &path));
    }
    Ok(output)
}
