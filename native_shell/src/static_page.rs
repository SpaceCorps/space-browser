//! Bounded immutable static snapshots with verified same-origin static assets.
use crate::PageId;
use space_browser::{css, html, layout};
use space_browser_network::{Limits, MAX_URL_BYTES, Origin, Resource, ResourceKind};
use std::sync::Arc;

pub const MAX_RESPONSE_BYTES: usize = 512 * 1024;
const MAX_SNAPSHOT_BYTES: usize = 2 * 1024 * 1024;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    TooLarge,
    UnsupportedMedia,
    UnsupportedCharset,
    InvalidText,
    InvalidOrigin,
}

/// The network crate establishes actual transport and origin. This adapter
/// additionally validates the final origin and exact media before commit.
#[derive(Clone, Eq, PartialEq)]
pub struct RemoteSnapshot {
    address: String,
    origin: String,
    status: u16,
    html: Vec<u8>,
    assets: crate::static_assets::Assets,
}
impl std::fmt::Debug for RemoteSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteSnapshot")
            .field("status", &self.status)
            .field("bytes", &self.html.len())
            .finish_non_exhaustive()
    }
}
impl RemoteSnapshot {
    pub fn from_resource(r: Resource) -> Result<Self, Error> {
        if r.body.len() > MAX_RESPONSE_BYTES {
            return Err(Error::TooLarge);
        }
        if Origin::from_url(&r.final_url).ok().as_ref() != Some(&r.origin)
            || !(100..=599).contains(&r.status)
            || r.final_url.as_str().len() > MAX_URL_BYTES
            || !r.final_url.as_str().is_ascii()
            || r.final_url.fragment().is_some()
        {
            return Err(Error::InvalidOrigin);
        }
        let charset = r.media.charset.as_deref().unwrap_or("utf-8");
        let ascii =
            charset.eq_ignore_ascii_case("us-ascii") || charset.eq_ignore_ascii_case("ascii");
        if !ascii && !charset.eq_ignore_ascii_case("utf-8") && !charset.eq_ignore_ascii_case("utf8")
        {
            return Err(Error::UnsupportedCharset);
        }
        if ascii && !r.body.is_ascii() {
            return Err(Error::InvalidText);
        }
        let text = std::str::from_utf8(&r.body).map_err(|_| Error::InvalidText)?;
        let html = match r.media.kind {
            ResourceKind::Html => r.body,
            ResourceKind::PlainText => {
                let mut out = String::from(
                    "<!doctype html><html><head><title>Plain text</title><style>body{background-color:white;color:#1f2937;font-size:16px;margin:20px;} pre{font-size:14px;}</style></head><body><pre>",
                );
                for c in text.chars() {
                    match c {
                        '&' => out.push_str("&amp;"),
                        '<' => out.push_str("&lt;"),
                        '>' => out.push_str("&gt;"),
                        c => out.push(c),
                    }
                    if out.len() > MAX_SNAPSHOT_BYTES - 32 {
                        return Err(Error::TooLarge);
                    }
                }
                out.push_str("</pre></body></html>");
                out.into_bytes()
            }
            _ => return Err(Error::UnsupportedMedia),
        };
        if html.len() + r.final_url.as_str().len() + r.origin.as_str().len() > MAX_SNAPSHOT_BYTES {
            return Err(Error::TooLarge);
        }
        Ok(Self {
            address: r.final_url.to_string(),
            origin: r.origin.as_str().to_owned(),
            status: r.status,
            html,
            assets: crate::static_assets::Assets::default(),
        })
    }
    pub(crate) fn attach_assets(
        &mut self,
        assets: crate::static_assets::Assets,
        final_url: &str,
        origin: &str,
    ) {
        if final_url == self.address
            && origin == self.origin
            && self.html.len() + self.address.len() + self.origin.len() + assets.bytes()
                <= MAX_SNAPSHOT_BYTES
        {
            self.assets = assets;
        }
    }
    pub fn origin(&self) -> &str {
        &self.origin
    }
    pub fn address(&self) -> &str {
        &self.address
    }
    pub fn status(&self) -> u16 {
        self.status
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Source {
    Local(PageId),
    Remote(Arc<RemoteSnapshot>),
}
impl Source {
    pub fn local(&self) -> Option<PageId> {
        match self {
            Self::Local(p) => Some(*p),
            Self::Remote(_) => None,
        }
    }
    pub fn address(&self) -> &str {
        match self {
            Self::Local(p) => p.address(),
            Self::Remote(p) => p.address(),
        }
    }
    pub fn html(&self) -> &[u8] {
        match self {
            Self::Local(p) => p.html(),
            Self::Remote(p) => &p.html,
        }
    }
    pub fn bytes(&self) -> usize {
        match self {
            Self::Local(_) => 0,
            Self::Remote(p) => p.html.len() + p.address.len() + p.origin.len() + p.assets.bytes(),
        }
    }
    pub(crate) fn assets(&self) -> Option<&crate::static_assets::Assets> {
        match self {
            Self::Local(_) => None,
            Self::Remote(p) => Some(&p.assets),
        }
    }
    pub(crate) fn cache_scope(&self) -> Option<css::CacheScope> {
        let (origin, policy) = match self {
            Self::Local(_) => ("local:fixture", "trusted-local-v1".to_owned()),
            Self::Remote(p) => (p.origin.as_str(), p.assets.policy()),
        };
        css::CacheScope::new(origin, self.address(), &policy).ok()
    }
    pub fn status(&self) -> String {
        match self {
            Self::Local(_) => "Local document loaded".into(),
            Self::Remote(p) => format!(
                "HTTP {} / static preview / scripts disabled / {} assets, {} failed",
                p.status, p.assets.planned, p.assets.failed
            ),
        }
    }
    pub fn html_limits(&self) -> html::Limits {
        if self.local().is_some() {
            return html::Limits::default();
        }
        html::Limits {
            max_input_bytes: MAX_SNAPSHOT_BYTES,
            max_token_bytes: 64 * 1024,
            max_attributes: 64,
            text_chunk_bytes: 8192,
            max_nodes: 8192,
            max_depth: 64,
            max_dom_bytes: 4 * 1024 * 1024,
        }
    }
    pub fn css_limits(&self) -> css::Limits {
        if self.local().is_some() {
            return css::Limits::default();
        }
        css::Limits {
            max_source_bytes: 128 * 1024,
            max_tokens: 32000,
            max_token_bytes: 8192,
            max_rules: 1024,
            max_selectors: 2048,
            max_declarations: 8192,
            max_selector_parts: 12,
            max_simple_selectors: 24,
            max_match_work: 2_000_000,
            max_value_bytes: 256 * 1024,
            max_styles: 8192,
        }
    }
    pub fn layout_limits(&self) -> layout::Limits {
        if self.local().is_some() {
            return layout::Limits::default();
        }
        layout::Limits {
            max_nodes: 8192,
            max_depth: 64,
            max_draw_items: 20_000,
            max_text_bytes: 1024 * 1024,
            max_retained_bytes: 4 * 1024 * 1024,
            max_extent: 100_000,
        }
    }
}
pub fn is_typed_web_address(s: &str) -> bool {
    s.len() <= MAX_URL_BYTES
        && s.is_ascii()
        && (s.starts_with("https://") || s.starts_with("http://"))
        && !s
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
}
pub fn fetch_limits() -> Limits {
    Limits {
        body_bytes: MAX_RESPONSE_BYTES,
        ..Limits::default()
    }
}

/// A monotonically increasing request ID prevents a superseded/cancelled
/// response from entering another tab or replacing a newer document.
#[derive(Default)]
pub struct RequestGate {
    serial: u64,
    pending: Option<u64>,
}
impl RequestGate {
    pub fn begin(&mut self) -> Option<u64> {
        self.serial = self.serial.checked_add(1)?;
        self.pending = Some(self.serial);
        Some(self.serial)
    }
    pub fn cancel(&mut self) -> bool {
        self.pending.take().is_some()
    }
    pub fn accept(&mut self, id: u64) -> bool {
        if self.pending == Some(id) {
            self.pending = None;
            true
        } else {
            false
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BrowserShell, Dpi, SurfaceSize};
    fn response(url: &str, kind: ResourceKind, body: &[u8]) -> Resource {
        let final_url = url.parse().unwrap();
        let origin = Origin::from_url(&final_url).unwrap();
        Resource {
            final_url,
            origin,
            status: 200,
            redirect_count: 0,
            media: space_browser_network::Media {
                essence: Some("text/html".into()),
                charset: Some("utf-8".into()),
                kind,
            },
            body: body.to_vec(),
        }
    }
    #[test]
    fn exact_origin_media_charset_and_body_bounds() {
        let mut r = response("https://example.test/a", ResourceKind::Html, b"<p>a</p>");
        r.origin = response("https://other.test", ResourceKind::Html, b"").origin;
        assert_eq!(RemoteSnapshot::from_resource(r), Err(Error::InvalidOrigin));
        let mut r = response("https://example.test", ResourceKind::Html, b"x");
        r.media.charset = Some("latin-1".into());
        assert_eq!(
            RemoteSnapshot::from_resource(r),
            Err(Error::UnsupportedCharset)
        );
        assert_eq!(
            RemoteSnapshot::from_resource(response(
                "https://example.test",
                ResourceKind::Download,
                b"x"
            )),
            Err(Error::UnsupportedMedia)
        );
        assert_eq!(
            RemoteSnapshot::from_resource(response(
                "https://example.test",
                ResourceKind::Html,
                &vec![b'x'; MAX_RESPONSE_BYTES + 1]
            )),
            Err(Error::TooLarge)
        );
    }
    #[test]
    fn plain_text_is_inert_and_history_restores_exact_static_snapshot() {
        let mut b = BrowserShell::new(
            SurfaceSize {
                width: 1180,
                height: 760,
            },
            Dpi::from_scale(1.),
        )
        .unwrap();
        let p = RemoteSnapshot::from_resource(response(
            "https://example.test/final",
            ResourceKind::PlainText,
            b"<a href='local:guide'>not a link</a>",
        ))
        .unwrap();
        b.commit_static(p).unwrap();
        assert_eq!(b.committed_address(), "https://example.test/final");
        assert!(b.document().first_element("a").is_none());
        assert_eq!(b.page_id(), None);
        b.back().unwrap();
        assert_eq!(b.page_id(), Some(PageId::Home));
        b.forward().unwrap();
        assert!(b.is_remote());
        b.reload().unwrap();
        assert!(b.is_remote());
    }
    #[test]
    fn remote_local_link_is_never_an_authorized_local_click() {
        let mut b = BrowserShell::new(
            SurfaceSize {
                width: 1180,
                height: 760,
            },
            Dpi::from_scale(1.),
        )
        .unwrap();
        b.commit_static(
            RemoteSnapshot::from_resource(response(
                "https://example.test",
                ResourceKind::Html,
                b"<html><body><a href='local:guide'>Do not follow</a></body></html>",
            ))
            .unwrap(),
        )
        .unwrap();
        let v = b
            .display()
            .visible(b.scroll())
            .find(|v| {
                matches!(
                    v.command.kind,
                    layout::DrawKind::Text { .. } | layout::DrawKind::GradientText { .. }
                )
            })
            .unwrap();
        let r = b.geometry().content_pixels(v.clip);
        b.click(r.x + 1, r.y + 1).unwrap();
        assert!(b.is_remote());
    }
    #[test]
    fn history_byte_cap_and_failed_parse_are_transactional() {
        let mut b = BrowserShell::new(
            SurfaceSize {
                width: 1180,
                height: 760,
            },
            Dpi::from_scale(1.),
        )
        .unwrap();
        let mut body = b"<html><body><p>small visible text</p>".to_vec();
        for _ in 0..3 {
            body.extend_from_slice(b"<!--");
            body.extend(std::iter::repeat_n(b'x', 50 * 1024));
            body.extend_from_slice(b"-->");
        }
        body.extend_from_slice(b"</body></html>");
        for i in 0..40 {
            let address = format!("https://example.test/{i}");
            b.commit_static(
                RemoteSnapshot::from_resource(response(&address, ResourceKind::Html, &body))
                    .unwrap(),
            )
            .unwrap();
            assert!(b.history_bytes() <= 2 * 1024 * 1024);
        }
        assert_eq!(b.committed_address(), "https://example.test/39");
        assert!(b.history_len() < 20); // Byte cap, not just 32-entry cap.
        let prior = b.history_len();
        // Deliberate excessive nesting, not raw text: reject before replacing visible page.
        let deeply_nested = vec![b"<div>".as_slice(); 128].concat();
        let snapshot2 = RemoteSnapshot::from_resource(response(
            "https://example.test/deep",
            ResourceKind::Html,
            &deeply_nested,
        ))
        .unwrap();
        assert!(b.commit_static(snapshot2).is_err());
        assert_eq!(b.history_len(), prior);
        assert_eq!(b.committed_address(), "https://example.test/39");
    }
    #[tokio::test]
    async fn actual_http_loopback_scoped_fixture_commits_final_document() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut client, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            let n = client.read(&mut request).await.unwrap();
            assert!(n > 0);
            let body=b"<!doctype html><html><head><title>Loopback fixture</title></head><body><p>Actual HTTP bytes</p></body></html>";
            client.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).as_bytes()).await.unwrap();
            client.write_all(body).await.unwrap();
        });
        let mut scope = space_browser_network::Scope::new();
        scope.allow_exact_loopback(&address).unwrap();
        let resource = space_browser_network::fetch(&scope, &address, fetch_limits())
            .await
            .unwrap();
        server.await.unwrap();
        let mut b = BrowserShell::new(
            SurfaceSize {
                width: 1180,
                height: 760,
            },
            Dpi::from_scale(1.),
        )
        .unwrap();
        b.commit_static(RemoteSnapshot::from_resource(resource).unwrap())
            .unwrap();
        let mut canvas = crate::paint::Canvas::new(SurfaceSize {
            width: 1180,
            height: 760,
        })
        .unwrap();
        let painter = crate::paint::Painter::system().unwrap();
        let stats = painter.paint(&b, &mut canvas).unwrap();
        assert!(stats.commands > 0 && stats.glyphs > 0);
        assert_eq!(b.title(), "Loopback fixture");
        assert_eq!(b.committed_address(), address);
        assert!(b.is_remote());
        // The public human-navigation route must reject literal loopback; scope is test-only.
        assert!(
            space_browser_network::fetch_user_navigation(&address, fetch_limits())
                .await
                .is_err()
        );
    }
    #[test]
    fn requests_never_accept_stale_or_cancelled_and_typed_scope_is_narrow() {
        let mut g = RequestGate::default();
        let a = g.begin().unwrap();
        let b = g.begin().unwrap();
        assert!(!g.accept(a));
        assert!(g.cancel());
        assert!(!g.accept(b));
        let c = g.begin().unwrap();
        assert!(g.accept(c));
        assert!(!g.accept(c));
        assert!(is_typed_web_address("https://example.test/a"));
        assert!(!is_typed_web_address("file:///tmp/x"));
        assert!(!is_typed_web_address("https://example.test/ a"));
    }
}
