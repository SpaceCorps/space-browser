//! Bounded HTTP(S) Chrome-style match-pattern subset. No network authority.
use crate::Error;
use url::{Host, Url};
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
enum Scheme {
    Http,
    Https,
    Any,
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
enum Domain {
    Exact(String),
    Subdomains(String),
    Any,
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct HostPattern {
    canonical: String,
    scheme: Scheme,
    domain: Domain,
    port: Option<u16>,
    path: String,
}
impl HostPattern {
    pub fn parse(raw: &str) -> Result<Self, Error> {
        if raw.is_empty()
            || raw.len() > 512
            || !raw.is_ascii()
            || raw
                .bytes()
                .any(|b| b.is_ascii_whitespace() || b.is_ascii_control() || b == b'\\')
        {
            return Err(Error::InvalidPattern);
        }
        if raw == "<all_urls>" {
            return Ok(Self {
                canonical: raw.into(),
                scheme: Scheme::Any,
                domain: Domain::Any,
                port: None,
                path: "/*".into(),
            });
        }
        let (scheme, rest) = raw.split_once("://").ok_or(Error::InvalidPattern)?;
        let scheme = match scheme {
            "http" => Scheme::Http,
            "https" => Scheme::Https,
            "*" => Scheme::Any,
            _ => return Err(Error::UnsupportedPattern),
        };
        let (host, path) = rest.split_once('/').ok_or(Error::InvalidPattern)?;
        if host.is_empty()
            || host.contains('@')
            || host.contains('[')
            || host.contains(']')
            || path.contains('#')
        {
            return Err(Error::InvalidPattern);
        }
        let (host, port) = match host.rsplit_once(':') {
            Some((h, "*")) => (h, None),
            Some((h, p)) => {
                let v = p
                    .parse::<u16>()
                    .ok()
                    .filter(|v| *v > 0)
                    .ok_or(Error::InvalidPattern)?;
                (h, Some(v))
            }
            None => (host, None),
        };
        let domain = if host == "*" {
            Domain::Any
        } else if let Some(h) = host.strip_prefix("*.") {
            Domain::Subdomains(canonical_domain(h)?)
        } else {
            Domain::Exact(canonical_domain(host)?)
        };
        let scheme_text = match scheme {
            Scheme::Http => "http",
            Scheme::Https => "https",
            Scheme::Any => "*",
        };
        let host_text = match &domain {
            Domain::Exact(d) => d.clone(),
            Domain::Subdomains(d) => format!("*.{d}"),
            Domain::Any => "*".to_owned(),
        };
        let port_text = port.map(|p| format!(":{p}")).unwrap_or_default();
        let path = format!("/{path}");
        Ok(Self {
            canonical: format!("{scheme_text}://{host_text}{port_text}{path}"),
            scheme,
            domain,
            port,
            path,
        })
    }
    pub fn as_str(&self) -> &str {
        &self.canonical
    }
    pub fn is_broad(&self) -> bool {
        matches!(self.domain, Domain::Any | Domain::Subdomains(_)) || self.scheme == Scheme::Any
    }
    /// Host permission path is syntactically required but not used to scope
    /// origin operations. This is metadata, not permission to fetch.
    pub fn matches_host(&self, url: &str) -> bool {
        self.matches(url, false)
    }
    /// Declarative content scripts honor the path and query wildcard pattern.
    pub fn matches_content(&self, url: &str) -> bool {
        self.matches(url, true)
    }
    fn matches(&self, url: &str, content: bool) -> bool {
        if url.len() > 4096
            || url
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
        {
            return false;
        }
        let Ok(url) = Url::parse(url) else {
            return false;
        };
        if !url.username().is_empty() || url.password().is_some() {
            return false;
        }
        if !matches!(
            (self.scheme, url.scheme()),
            (Scheme::Http, "http") | (Scheme::Https, "https") | (Scheme::Any, "http" | "https")
        ) {
            return false;
        }
        let Some(Host::Domain(host)) = url.host() else {
            return false;
        };
        if !public_domain(host) {
            return false;
        }
        if self
            .port
            .is_some_and(|p| Some(p) != url.port_or_known_default())
        {
            return false;
        }
        let matched = match &self.domain {
            Domain::Any => true,
            Domain::Exact(d) => host == d,
            Domain::Subdomains(d) => {
                host == d
                    || host
                        .strip_suffix(d)
                        .is_some_and(|prefix| prefix.ends_with('.'))
            }
        };
        if !matched {
            return false;
        }
        if !content {
            return true;
        }
        let path = match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_owned(),
        };
        glob(&self.path, &path)
    }
}
fn public_domain(host: &str) -> bool {
    let h = host.trim_end_matches('.');
    h == host
        && h.contains('.')
        && !h.is_empty()
        && !h.ends_with(".localhost")
        && !h.ends_with(".local")
        && !h.ends_with(".internal")
        && !h.ends_with(".home.arpa")
        && !h.ends_with(".invalid")
        && !h.ends_with(".test")
        && !h.ends_with(".onion")
}
fn canonical_domain(input: &str) -> Result<String, Error> {
    if input.is_empty()
        || input.contains('*')
        || input.contains(':')
        || input.contains('%')
        || input.contains('?')
        || input.contains('/')
        || input.contains('#')
    {
        return Err(Error::InvalidPattern);
    }
    let url = Url::parse(&format!("https://{input}/")).map_err(|_| Error::InvalidPattern)?;
    match url.host() {
        Some(Host::Domain(h))
            if public_domain(h)
                && h.split('.').all(|label| {
                    !label.is_empty()
                        && !label.starts_with('-')
                        && !label.ends_with('-')
                        && label
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                }) =>
        {
            Ok(h.to_owned())
        }
        _ => Err(Error::UnsupportedPattern),
    }
}
fn glob(pattern: &str, text: &str) -> bool {
    let Some((prefix, rest)) = pattern.split_once('*') else {
        return pattern == text;
    };
    let Some(mut remaining) = text.strip_prefix(prefix) else {
        return false;
    };
    let (middle, suffix) = rest.rsplit_once('*').unwrap_or(("", rest));
    let Some(trimmed) = remaining.strip_suffix(suffix) else {
        return false;
    };
    remaining = trimmed;
    for chunk in middle.split('*').filter(|s| !s.is_empty()) {
        let Some(i) = remaining.find(chunk) else {
            return false;
        };
        remaining = &remaining[i + chunk.len()..];
    }
    true
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn patterns() {
        let p = HostPattern::parse("https://*.example.com:8443/path*end?x=*").unwrap();
        assert!(p.matches_content("https://a.example.com:8443/path/a/end?x=2"));
        assert!(p.matches_content("https://example.com:8443/pathend?x=2"));
        assert!(!p.matches_content("https://badexample.com:8443/pathend?x=2"));
        assert!(!p.matches_content("https://a.example.com/pathend?x=2"));
        assert!(p.matches_host("https://a.example.com:8443/other"));
        for bad in [
            "file:///x",
            "http://127.0.0.1/*",
            "http://localhost/*",
            "https://*.com/*",
            "https://a.*.com/*",
            "https://user@a.example.com/*",
            "https://a.example.com:0/*",
            "https://example.com:8443",
            "https://example.com/*#x",
        ] {
            assert!(HostPattern::parse(bad).is_err(), "{bad}")
        }
        let broad = HostPattern::parse("<all_urls>").unwrap();
        assert!(broad.matches_content("https://example.com/x"));
        for bad in [
            "http://127.0.0.1/x",
            "http://10.0.0.1/x",
            "http://a.internal/x",
            "file:///x",
            "data:text/plain,x",
            "https://user:pw@example.com/x",
        ] {
            assert!(!broad.matches_content(bad));
        }
    }
}
