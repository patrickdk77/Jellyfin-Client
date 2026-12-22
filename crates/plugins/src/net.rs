use url::{Host, Url};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetRule {
    pub host: String,
    pub subdomains: bool,
    pub http: bool,
    pub port: Option<u16>,
}

impl NetRule {
    pub fn parse(entry: &str) -> Result<Self, String> {
        let invalid =
            || format!("\"net:{entry}\" must name one host, for example net:api.example.com or net:*.example.com");
        let (http, rest) = match entry.split_once("://") {
            Some(("http", rest)) => (true, rest),
            Some(("https", rest)) => (false, rest),
            Some(_) => return Err(invalid()),
            None => (false, entry),
        };
        let (subdomains, name) = rest.strip_prefix("*.").map_or((false, rest), |name| (true, name));
        if name.is_empty() || name.contains(['/', '\\', '@', '?', '#', '*', '%']) || name.contains(char::is_whitespace)
        {
            return Err(invalid());
        }
        let url = Url::parse(&format!("{}://{name}", if http { "http" } else { "https" })).map_err(|_| invalid())?;
        let host = url.host_str().ok_or_else(invalid)?.trim_end_matches('.').to_owned();
        if subdomains && !(matches!(url.host(), Some(Host::Domain(_))) && host.contains('.')) {
            return Err(invalid());
        }
        Ok(Self {
            host,
            subdomains,
            http,
            port: url.port(),
        })
    }

    pub fn allows(&self, url: &Url) -> bool {
        let Some(host) = url.host_str().map(|host| host.trim_end_matches('.')) else {
            return false;
        };
        let host_matches = if self.subdomains {
            host.strip_suffix(&self.host)
                .is_some_and(|prefix| prefix.len() > 1 && prefix.ends_with('.'))
        } else {
            host == self.host
        };
        host_matches && url.port() == self.port && (url.scheme() == "https" || (self.http && url.scheme() == "http"))
    }
}

pub(crate) fn api_path(path: &str) -> Result<String, String> {
    let relative = path.strip_prefix('/').unwrap_or(path);
    let mut decoded = relative.to_owned();
    while let Some(at) = decoded.find('%') {
        let byte = decoded
            .get(at + 1..at + 3)
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .filter(|byte| (0x20..0x7f).contains(byte))
            .ok_or_else(|| format!("\"{path}\" has an escape that is not allowed in an API path"))?;
        decoded.replace_range(at..at + 3, (byte as char).encode_utf8(&mut [0; 4]));
    }
    if decoded.contains(['?', '#']) {
        return Err(format!(
            "\"{path}\" must not contain a query. Pass it as the query option."
        ));
    }
    let unsafe_path = decoded.contains(['\\', ':'])
        || decoded.contains(char::is_control)
        || decoded
            .trim_end_matches('/')
            .split('/')
            .any(|part| matches!(part.trim(), "" | "." | ".."));
    if unsafe_path {
        return Err(format!(
            "\"{path}\" must be a path on the Jellyfin server, for example Items/123"
        ));
    }
    let lower = decoded.to_ascii_lowercase();
    let first = lower.split('/').next().unwrap_or_default();
    if matches!(first, "auth" | "quickconnect" | "startup") || lower.starts_with("users/authenticate") {
        return Err(format!("\"{path}\" handles sign-in and is not available to plugins"));
    }
    Ok(format!("/{relative}"))
}

pub(crate) fn redact(mut text: String) -> String {
    let lower = text.to_ascii_lowercase();
    let mut spans = Vec::new();
    for key in ["api_key=", "apikey=", "accesstoken\":\"", "accesstoken\": \""] {
        for (at, _) in lower.match_indices(key) {
            let start = at + key.len();
            let end = text[start..]
                .find(['&', '"', '\\', ' ', '#'])
                .map_or(text.len(), |len| start + len);
            spans.push(start..end);
        }
    }
    spans.sort_by_key(|span| std::cmp::Reverse(span.start));
    for span in spans {
        text.replace_range(span, "");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allows(rule: &str, url: &str) -> bool {
        NetRule::parse(rule).unwrap().allows(&Url::parse(url).unwrap())
    }

    #[test]
    fn rules_match_hosts() {
        assert!(allows("api.example.com", "https://API.example.com/x"));
        assert!(!allows("api.example.com", "http://api.example.com/x"));
        assert!(!allows("api.example.com", "https://api.example.com.evil.org/x"));
        assert!(!allows("api.example.com", "https://api.example.com@evil.org/x"));
        assert!(!allows("api.example.com", "https://api.example.com:8443/x"));
        assert!(allows("*.example.com", "https://a.b.example.com/"));
        assert!(!allows("*.example.com", "https://example.com/"));
        assert!(!allows("*.example.com", "https://notexample.com/"));
        assert!(allows("http://127.0.0.1:9000", "http://0x7f.1:9000/"));
        assert!(!allows("*.example.com", "http://127.0.0.1/"));
        for bad in [
            "",
            "*",
            "*.com",
            "*.0.0.1",
            "a/b",
            "ftp://a.com",
            "user@a.com",
            "*.*.com",
        ] {
            assert!(NetRule::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn paths_stay_on_the_server() {
        for good in [
            "Items",
            "/Items/1/Images/Primary",
            "Users/{userId}/Items/",
            "Genres/Sci%20Fi",
        ] {
            assert!(api_path(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "//evil.com/x",
            "https://evil.com",
            "Items/../System",
            "Items/%2e%2e/System",
            "Items/%252e%252e/System",
            "Items%2f..%2fSystem",
            "Items\\..\\System",
            "Items/%5c",
            "Items/./x",
            "Items?x=1",
            "Items%3Fx",
            "Items/%00",
            "Items/%zz",
            "Auth/Keys",
            "/%41uth/Keys",
            "users/AuthenticateByName",
        ] {
            assert!(api_path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn tokens_are_redacted() {
        let text = r#"{"TranscodingUrl":"/v?a=1&ApiKey=secret&b=2","u":"/x?api_key=secret","AccessToken":"secret"}"#;
        let clean = redact(text.into());
        assert!(!clean.contains("secret"));
        assert!(clean.contains("&b=2"));
    }
}
