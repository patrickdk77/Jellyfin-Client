use std::sync::Arc;

pub(crate) fn resolve(base: Option<&str>, url: &str) -> Arc<str> {
    let url = url.trim();
    let scheme = |text: &str| {
        text.find(':').filter(|end| {
            text[..*end]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        })
    };
    let Some(base) = base.filter(|_| !url.is_empty() && !url.starts_with('#') && scheme(url).is_none()) else {
        return url.into();
    };
    let base = base.split(['?', '#']).next().unwrap_or(base);
    let after_scheme = scheme(base).map_or(0, |end| end + 1);
    if url.starts_with("//") {
        return format!("{}{url}", &base[..after_scheme]).into();
    }
    let path_start = match base[after_scheme..].strip_prefix("//") {
        Some(rest) => after_scheme + 2 + rest.find('/').unwrap_or(rest.len()),
        None => after_scheme,
    };
    let (origin, base_path) = base.split_at(path_start);
    let (path, suffix) = url.split_at(url.find(['?', '#']).unwrap_or(url.len()));
    let rooted = path.starts_with('/');
    let directory = match base_path.rfind('/') {
        Some(end) if !rooted => &base_path[..end],
        _ => "",
    };
    let mut segments: Vec<&str> = directory.split('/').filter(|segment| !segment.is_empty()).collect();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            _ => segments.push(segment),
        }
    }
    let lead = if rooted || base_path.starts_with('/') || !origin.is_empty() {
        "/"
    } else {
        ""
    };
    let tail = if path.ends_with('/') { "/" } else { "" };
    format!("{origin}{lead}{}{tail}{suffix}", segments.join("/")).into()
}

#[cfg(test)]
mod tests {
    use super::resolve;

    #[test]
    fn resolves_relative_urls() {
        let base = Some("https://host.dev/themes/a/main.css?v=1");
        for (url, expected) in [
            ("img/x.png", "https://host.dev/themes/a/img/x.png"),
            ("../b/x.png?y=../z", "https://host.dev/themes/b/x.png?y=../z"),
            ("/x.png", "https://host.dev/x.png"),
            ("//cdn.dev/x.png", "https://cdn.dev/x.png"),
            ("data:image/png;base64,AA", "data:image/png;base64,AA"),
            ("http://other.dev/x", "http://other.dev/x"),
            ("#mask", "#mask"),
        ] {
            assert_eq!(&*resolve(base, url), expected);
        }
        assert_eq!(&*resolve(None, "a.png"), "a.png");
        assert_eq!(&*resolve(Some("themes/a.css"), "b.png"), "themes/b.png");
    }
}
