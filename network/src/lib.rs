//! Real asynchronous HTTP(S) navigation with a trusted host's explicit origin grants.
//! No cookies, credentials, proxy, local file loading, page execution or automatic cross-origin permission.
use reqwest::{
    Client, StatusCode,
    header::{
        ACCEPT, ACCEPT_ENCODING, CONTENT_DISPOSITION, CONTENT_ENCODING, CONTENT_TYPE, LOCATION,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};
use url::{Host, Url};

pub const MAX_URL_BYTES: usize = 8192;
pub const MAX_ORIGINS: usize = 32;
pub const MAX_DNS_ADDRESSES: usize = 32;
pub const HARD_MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
pub const HARD_MAX_REDIRECTS: u8 = 8;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Origin(String);
impl Origin {
    pub fn from_url(url: &Url) -> Result<Self, FetchError> {
        validate(url)?;
        Ok(Self(url.origin().ascii_serialization()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Grant {
    Public,
    ExactLoopback,
}
/// Trusted UI/engine capability. Empty denies all navigation. Never populated by response headers,
/// JavaScript, page tools or arbitrary redirect URLs.
#[derive(Clone, Debug, Default)]
pub struct Scope {
    grants: BTreeMap<Origin, Grant>,
}
impl Scope {
    pub fn new() -> Self {
        Self::default()
    }
    /// User/host-approved exact HTTP/HTTPS origin. Public addresses only; scheme and port matter.
    pub fn allow_public(&mut self, url: &str) -> Result<Origin, FetchError> {
        let parsed = parse_url(url)?;
        let origin = Origin::from_url(&parsed)?;
        validate_public_destination(&parsed)?;
        self.insert(origin, Grant::Public)
    }
    /// Explicit local development/fixture grant for one literal loopback origin and port.
    /// Never automatically granted on a public navigation; no hostname/DNS or private LAN expansion.
    pub fn allow_exact_loopback(&mut self, url: &str) -> Result<Origin, FetchError> {
        let parsed = parse_url(url)?;
        let host = parsed.host().ok_or(FetchError::InvalidUrl)?;
        let valid = match host {
            Host::Ipv4(ip) => ip.is_loopback(),
            Host::Ipv6(ip) => ip.is_loopback(),
            Host::Domain(_) => false,
        };
        if !valid {
            return Err(FetchError::AddressForbidden);
        }
        self.insert(Origin::from_url(&parsed)?, Grant::ExactLoopback)
    }
    fn insert(&mut self, origin: Origin, grant: Grant) -> Result<Origin, FetchError> {
        if !self.grants.contains_key(&origin) && self.grants.len() == MAX_ORIGINS {
            return Err(FetchError::ScopeLimit);
        }
        self.grants.insert(origin.clone(), grant);
        Ok(origin)
    }
    pub fn revoke(&mut self, origin: &Origin) {
        self.grants.remove(origin);
    }
    fn grant(&self, url: &Url) -> Result<Grant, FetchError> {
        self.grants
            .get(&Origin::from_url(url)?)
            .copied()
            .ok_or(FetchError::PermissionDenied)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub body_bytes: usize,
    pub redirects: u8,
    /// Inclusive across DNS, all hops, headers and body. Dropping the future also cancels it.
    pub total: Duration,
    pub connect: Duration,
    pub read: Duration,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            body_bytes: 8 * 1024 * 1024,
            redirects: 5,
            total: Duration::from_secs(30),
            connect: Duration::from_secs(8),
            read: Duration::from_secs(10),
        }
    }
}
impl Limits {
    fn validate(self) -> Result<(), FetchError> {
        if self.body_bytes == 0
            || self.body_bytes > HARD_MAX_BODY_BYTES
            || self.redirects > HARD_MAX_REDIRECTS
            || self.total.is_zero()
            || self.total > Duration::from_secs(120)
            || self.connect.is_zero()
            || self.connect > self.total
            || self.read.is_zero()
            || self.read > self.total
        {
            return Err(FetchError::InvalidLimits);
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FetchError {
    InvalidUrl,
    UnsupportedScheme,
    UnsupportedFragment,
    CredentialsForbidden,
    PermissionDenied,
    TrackerBlocked,
    ScopeLimit,
    InvalidLimits,
    AddressForbidden,
    DnsFailure,
    TooManyAddresses,
    Transport,
    Timeout,
    RedirectLocation,
    RedirectLimit,
    RedirectLoop,
    Downgrade,
    CrossTrustRedirect,
    UnsupportedEncoding,
    BodyTooLarge,
    InvalidMime,
    UnsupportedUpgrade,
}
impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "network fetch: {self:?}")
    }
}
impl std::error::Error for FetchError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceKind {
    Html,
    Css,
    JavaScript,
    RasterImage,
    PlainText,
    Json,
    Download,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Media {
    /// MIME essence, if explicitly provided. No content sniffing.
    pub essence: Option<String>,
    pub charset: Option<String>,
    pub kind: ResourceKind,
}
#[derive(Clone)]
pub struct Resource {
    pub final_url: Url,
    pub origin: Origin,
    pub status: u16,
    pub redirect_count: u8,
    pub media: Media,
    pub body: Vec<u8>,
}

impl std::fmt::Debug for Resource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resource")
            .field("origin", &self.origin)
            .field("status", &self.status)
            .field("redirect_count", &self.redirect_count)
            .field("media", &self.media)
            .field("body_bytes", &self.body.len())
            .finish_non_exhaustive()
    }
}

fn parse_url(input: &str) -> Result<Url, FetchError> {
    if input.len() > MAX_URL_BYTES {
        return Err(FetchError::InvalidUrl);
    }
    let mut url = Url::parse(input).map_err(|_| FetchError::InvalidUrl)?;
    validate(&url)?;
    url.set_fragment(None);
    Ok(url)
}
fn validate(url: &Url) -> Result<(), FetchError> {
    if url.as_str().len() > MAX_URL_BYTES {
        return Err(FetchError::InvalidUrl);
    }
    if !matches!(url.scheme(), "http" | "https") {
        return Err(FetchError::UnsupportedScheme);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(FetchError::CredentialsForbidden);
    }
    if url.host().is_none() || url.port_or_known_default().is_none() || url.port() == Some(0) {
        return Err(FetchError::InvalidUrl);
    }
    Ok(())
}
/// A pure resolved hyperlink, not a permission grant or network request.
/// Same-document fragments carry their exact canonical URL and decoded ID;
/// cross-document fragments are unsupported rather than silently discarded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LinkTarget {
    Fetch(String),
    Fragment { address: String, id: String },
}
fn decode_fragment(input: &str) -> Result<String, FetchError> {
    if input.len() > 768 {
        return Err(FetchError::UnsupportedFragment);
    }
    let mut out = Vec::with_capacity(input.len());
    let mut b = input.bytes();
    while let Some(c) = b.next() {
        if c == b'%' {
            let hi = b
                .next()
                .and_then(|v| (v as char).to_digit(16))
                .ok_or(FetchError::UnsupportedFragment)?;
            let lo = b
                .next()
                .and_then(|v| (v as char).to_digit(16))
                .ok_or(FetchError::UnsupportedFragment)?;
            out.push(((hi << 4) | lo) as u8);
        } else {
            out.push(c);
        }
        if out.len() > 256 {
            return Err(FetchError::UnsupportedFragment);
        }
    }
    let id = String::from_utf8(out).map_err(|_| FetchError::UnsupportedFragment)?;
    if id.chars().any(|c| c.is_control()) {
        return Err(FetchError::UnsupportedFragment);
    }
    Ok(id)
}
fn resolve_link(
    base: &str,
    href: &str,
    mut allowed: impl FnMut(&Url) -> Result<(), FetchError>,
) -> Result<LinkTarget, FetchError> {
    if href.is_empty()
        || href.len() > MAX_URL_BYTES
        || href
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(FetchError::InvalidUrl);
    }
    let base = parse_url(base)?;
    allowed(&base)?;
    let mut target = base.join(href).map_err(|_| FetchError::InvalidUrl)?;
    validate(&target)?;
    allowed(&target)?;
    if base.scheme() == "https" && target.scheme() == "http" {
        return Err(FetchError::Downgrade);
    }
    if let Some(fragment) = target.fragment() {
        let address = target.to_string();
        let id = decode_fragment(fragment)?;
        target.set_fragment(None);
        if target != base {
            return Err(FetchError::UnsupportedFragment);
        }
        return Ok(LinkTarget::Fragment { address, id });
    }
    Ok(LinkTarget::Fetch(target.to_string()))
}
/// Public human-click candidate resolution. No DNS/transport/permission side
/// effects. The actual fetch must still apply public destination and DNS/peer
/// checks at every hop. This never grants a domain to an agent.
pub fn resolve_user_link(base: &str, href: &str) -> Result<LinkTarget, FetchError> {
    resolve_link(base, href, validate_public_destination)
}
/// Same pure resolver under an explicit existing host scope, for trusted
/// fixtures and authorized callers. Does not extend or mutate that scope.
pub fn resolve_scoped_link(
    scope: &Scope,
    base: &str,
    href: &str,
) -> Result<LinkTarget, FetchError> {
    resolve_link(base, href, |u| scope.grant(u).map(|_| ()))
}
fn validate_public_destination(url: &Url) -> Result<(), FetchError> {
    validate(url)?;
    match url.host().ok_or(FetchError::InvalidUrl)? {
        Host::Ipv4(ip) if !is_public_ip(IpAddr::V4(ip)) => Err(FetchError::AddressForbidden),
        Host::Ipv6(ip) if !is_public_ip(IpAddr::V6(ip)) => Err(FetchError::AddressForbidden),
        Host::Domain(domain) if local_name(domain) => Err(FetchError::AddressForbidden),
        _ => Ok(()),
    }
}
// BEGIN GENERATED TRACKER HOSTS (privacy/tracker-hosts.tsv)
const TRACKER_EXACT: &[&str] = &[
    "api-eu.mixpanel.com",
    "api-in.mixpanel.com",
    "api-js.mixpanel.com",
    "api.eu.amplitude.com",
    "api.mixpanel.com",
    "api.segment.io",
    "api2.amplitude.com",
    "browser-intake-ap1-datadoghq.com",
    "browser-intake-ap2-datadoghq.com",
    "browser-intake-datadoghq.com",
    "browser-intake-datadoghq.eu",
    "browser-intake-uk1-datadoghq.com",
    "browser-intake-us3-datadoghq.com",
    "browser-intake-us5-datadoghq.com",
    "events.eu1.segmentapis.com",
];
const TRACKER_SUFFIX: &[&str] = &["google-analytics.com"];
// END GENERATED TRACKER HOSTS
// The URL parser supplies the canonical HTTP(S) hostname. Trim DNS root dots
// only for comparison; never rewrite the actual destination or grant.
fn tracker_blocked(url: &Url) -> bool {
    let Some(Host::Domain(domain)) = url.host() else {
        return false;
    };
    tracker_host_blocked(domain.trim_end_matches('.'))
}
fn tracker_host_blocked(host: &str) -> bool {
    TRACKER_EXACT.binary_search(&host).is_ok()
        || TRACKER_SUFFIX.iter().any(|&suffix| {
            host == suffix
                || host
                    .strip_suffix(suffix)
                    .is_some_and(|prefix| prefix.ends_with('.'))
        })
}
fn local_name(domain: &str) -> bool {
    let name = domain.trim_end_matches('.');
    !name.contains('.')
        || name == "localhost"
        || name.ends_with(".localhost")
        || name.ends_with(".local")
        || name.ends_with(".internal")
        || name.ends_with(".home.arpa")
}
/// Conservative public-unicast policy. Private, link-local, carrier NAT, benchmark/documentation,
/// IPv6 transition/special-use and mapped private ranges must never become public grant destinations.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => public_v6(ip),
    }
}
fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !ip.is_private()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_documentation()
        && a != 0
        && a < 224
        && !(a == 100 && (64..=127).contains(&b))
        && !(a == 192 && b == 0 && c == 0)
        && !(a == 192 && b == 88 && c == 99)
        && !(a == 198 && (b == 18 || b == 19))
}
fn public_v6(ip: Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return public_v4(mapped);
    }
    let s = ip.segments();
    (s[0] & 0xe000) == 0x2000
        && !(s[0] == 0x2001 && (s[1] < 0x0200 || s[1] == 0x0db8))
        && s[0] != 0x2002
        && s[0] != 0x3fff
}
fn check_address(grant: Grant, ip: IpAddr) -> bool {
    match grant {
        Grant::Public => is_public_ip(ip),
        Grant::ExactLoopback => ip.is_loopback(),
    }
}
async fn pinned_addresses(url: &Url, grant: Grant) -> Result<Vec<SocketAddr>, FetchError> {
    let port = url.port_or_known_default().ok_or(FetchError::InvalidUrl)?;
    let mut addresses = match url.host().ok_or(FetchError::InvalidUrl)? {
        Host::Ipv4(ip) => vec![SocketAddr::new(ip.into(), port)],
        Host::Ipv6(ip) => vec![SocketAddr::new(ip.into(), port)],
        Host::Domain(host) => {
            if grant != Grant::Public || local_name(host) {
                return Err(FetchError::AddressForbidden);
            }
            tokio::net::lookup_host((host, port))
                .await
                .map_err(|_| FetchError::DnsFailure)?
                .take(MAX_DNS_ADDRESSES + 1)
                .collect()
        }
    };
    if addresses.len() > MAX_DNS_ADDRESSES {
        return Err(FetchError::TooManyAddresses);
    }
    if addresses.is_empty() {
        return Err(FetchError::DnsFailure);
    }
    // Fail on mixed public/private answers; do not silently prefer public and later fallback to private.
    if addresses.iter().any(|a| !check_address(grant, a.ip())) {
        return Err(FetchError::AddressForbidden);
    }
    addresses.sort_unstable();
    addresses.dedup();
    Ok(addresses)
}
fn transport(error: reqwest::Error) -> FetchError {
    if error.is_timeout() {
        FetchError::Timeout
    } else {
        FetchError::Transport
    }
}
fn client(url: &Url, addresses: &[SocketAddr], limits: Limits) -> Result<Client, FetchError> {
    let mut builder = Client::builder()
        .tls_backend_rustls()
        .no_proxy()
        .referer(false)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(limits.connect)
        .read_timeout(limits.read)
        .timeout(limits.total)
        .pool_max_idle_per_host(0);
    // Pin the exact validated DNS answer to the original hostname: TLS verifies that hostname,
    // not the IP. IP literals connect directly. No second OS-resolution fallback or system proxy.
    if let Some(Host::Domain(domain)) = url.host() {
        builder = builder.resolve_to_addrs(domain, addresses);
    }
    builder.build().map_err(transport)
}
fn media(headers: &reqwest::header::HeaderMap) -> Result<Media, FetchError> {
    let mut values = headers.get_all(CONTENT_TYPE).iter();
    let Some(value) = values.next() else {
        return Ok(Media {
            essence: None,
            charset: None,
            kind: ResourceKind::Download,
        });
    };
    if values.next().is_some() || value.as_bytes().len() > 512 {
        return Err(FetchError::InvalidMime);
    }
    let mime: mime::Mime = value
        .to_str()
        .map_err(|_| FetchError::InvalidMime)?
        .parse()
        .map_err(|_| FetchError::InvalidMime)?;
    let essence = mime.essence_str().to_ascii_lowercase();
    let mut kind = match essence.as_str() {
        "text/html" => ResourceKind::Html,
        "text/css" => ResourceKind::Css,
        "text/javascript" | "application/javascript" => ResourceKind::JavaScript,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif" => {
            ResourceKind::RasterImage
        }
        "text/plain" => ResourceKind::PlainText,
        "application/json" => ResourceKind::Json,
        _ => ResourceKind::Download,
    };
    if headers.get_all(CONTENT_DISPOSITION).iter().any(|v| {
        v.to_str().is_ok_and(|s| {
            s.split(';')
                .next()
                .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("attachment"))
        })
    }) {
        kind = ResourceKind::Download;
    }
    let charset = mime
        .get_param(mime::CHARSET)
        .map(|p| p.as_str().to_ascii_lowercase());
    Ok(Media {
        essence: Some(essence),
        charset,
        kind,
    })
}
fn redirect(status: StatusCode) -> bool {
    matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308)
}
fn redirect_url(from: &Url, location: &str) -> Result<Url, FetchError> {
    if location.is_empty() || location.len() > MAX_URL_BYTES {
        return Err(FetchError::RedirectLocation);
    }
    let mut next = from
        .join(location)
        .map_err(|_| FetchError::RedirectLocation)?;
    validate(&next)?;
    if from.scheme() == "https" && next.scheme() == "http" {
        return Err(FetchError::Downgrade);
    }
    next.set_fragment(None);
    Ok(next)
}
/// Trusted browser navigation request. No arbitrary request headers or credentials in this API.
/// Cross-origin redirects need their own explicit scope grant; HTTPS downgrade is always denied.
pub async fn fetch(scope: &Scope, input: &str, limits: Limits) -> Result<Resource, FetchError> {
    limits.validate()?;
    let url = parse_url(input)?;
    tokio::time::timeout(
        limits.total,
        fetch_inner(Access::Scoped(scope), url, limits),
    )
    .await
    .map_err(|_| FetchError::Timeout)?
}
/// Trusted human-initiated top-level navigation, not an agent/tool permission.
/// A normal public redirect (e.g. identity provider to public app) needs no second click.
/// It still cannot enter local/private addresses, carry credentials or downgrade HTTPS.
/// Keep this API on the trusted UI side; automation must use `fetch` with explicit `Scope`.
pub async fn fetch_user_navigation(input: &str, limits: Limits) -> Result<Resource, FetchError> {
    limits.validate()?;
    let url = parse_url(input)?;
    validate_public_destination(&url)?;
    tokio::time::timeout(limits.total, fetch_inner(Access::UserPublic, url, limits))
        .await
        .map_err(|_| FetchError::Timeout)?
}
#[derive(Clone, Copy)]
enum Access<'a> {
    Scoped(&'a Scope),
    UserPublic,
}
impl Access<'_> {
    fn grant(self, url: &Url) -> Result<Grant, FetchError> {
        let grant = match self {
            Self::Scoped(scope) => scope.grant(url),
            Self::UserPublic => {
                validate_public_destination(url)?;
                Ok(Grant::Public)
            }
        }?;
        // Applied to initial requests and every redirect, before DNS or I/O.
        if tracker_blocked(url) {
            return Err(FetchError::TrackerBlocked);
        }
        Ok(grant)
    }
}
enum Hop {
    Redirect(Result<String, FetchError>),
    Complete {
        status: u16,
        media: Media,
        body: Vec<u8>,
    },
}
async fn fetch_inner(access: Access<'_>, url: Url, limits: Limits) -> Result<Resource, FetchError> {
    fetch_inner_with(access, url, limits, fetch_hop).await
}
// Private one-hop seam: the same admission/redirect loop guards the real
// transport and inert test responses. No public alternate transport API.
async fn fetch_inner_with<F, Fut>(
    access: Access<'_>,
    mut url: Url,
    limits: Limits,
    mut send: F,
) -> Result<Resource, FetchError>
where
    F: FnMut(Url, Grant, Limits) -> Fut,
    Fut: std::future::Future<Output = Result<Hop, FetchError>>,
{
    let mut seen = BTreeSet::new();
    let mut redirects = 0;
    loop {
        let grant = access.grant(&url)?;
        if !seen.insert(url.as_str().to_owned()) {
            return Err(FetchError::RedirectLoop);
        }
        match send(url.clone(), grant, limits).await? {
            Hop::Redirect(location) => {
                if redirects == limits.redirects {
                    return Err(FetchError::RedirectLimit);
                }
                let next = redirect_url(&url, &location?)?;
                // Recheck the approved origin, trust and tracker policy before
                // invoking any transport for the next destination.
                if access.grant(&next)? != grant {
                    return Err(FetchError::CrossTrustRedirect);
                }
                url = next;
                redirects += 1;
            }
            Hop::Complete {
                status,
                media,
                body,
            } => {
                return Ok(Resource {
                    origin: Origin::from_url(&url)?,
                    final_url: url,
                    status,
                    redirect_count: redirects,
                    media,
                    body,
                });
            }
        }
    }
}
async fn fetch_hop(url: Url, grant: Grant, limits: Limits) -> Result<Hop, FetchError> {
    let addresses = pinned_addresses(&url, grant).await?;
    let client = client(&url, &addresses, limits)?;
    let mut response = client.get(url.clone()).header(ACCEPT, "text/html, text/css, application/javascript, image/*, text/plain, application/json, */*;q=0.1")
        .header(ACCEPT_ENCODING, "identity").send().await.map_err(transport)?;
    // Defense in depth: the actual direct peer must be one of the checked/pinned answers.
    if !response
        .remote_addr()
        .is_some_and(|peer| addresses.contains(&peer))
    {
        return Err(FetchError::AddressForbidden);
    }
    let status = response.status();
    if redirect(status) {
        let location = (|| {
            let mut locations = response.headers().get_all(LOCATION).iter();
            let value = locations.next().ok_or(FetchError::RedirectLocation)?;
            if locations.next().is_some() {
                return Err(FetchError::RedirectLocation);
            }
            let location = value.to_str().map_err(|_| FetchError::RedirectLocation)?;
            if location.is_empty() || location.len() > MAX_URL_BYTES {
                return Err(FetchError::RedirectLocation);
            }
            Ok(location.to_owned())
        })();
        // Keep redirect-limit precedence in the shared loop, even if the
        // response has a malformed Location. No response body is read.
        return Ok(Hop::Redirect(location));
    }
    if status.is_informational() {
        return Err(FetchError::UnsupportedUpgrade);
    }
    for value in response.headers().get_all(CONTENT_ENCODING) {
        if !value
            .to_str()
            .is_ok_and(|s| s.trim().eq_ignore_ascii_case("identity"))
        {
            return Err(FetchError::UnsupportedEncoding);
        }
    }
    let media = media(response.headers())?;
    let declared = response.content_length();
    if declared.is_some_and(|n| n > limits.body_bytes as u64) {
        return Err(FetchError::BodyTooLarge);
    }
    // Bounded streaming accumulation. Do not preallocate based on untrusted Content-Length.
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        if chunk.len() > limits.body_bytes - body.len() {
            return Err(FetchError::BodyTooLarge);
        }
        let needed = body.len() + chunk.len();
        if needed > body.capacity() {
            // Grow geometrically, but never allocate toward an untrusted size beyond the cap.
            let capacity = body
                .capacity()
                .max(4096)
                .saturating_mul(2)
                .max(needed)
                .min(limits.body_bytes);
            body.try_reserve_exact(capacity - body.len())
                .map_err(|_| FetchError::BodyTooLarge)?;
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Hop::Complete {
        status: status.as_u16(),
        media,
        body,
    })
}

#[cfg(test)]
mod policy_tests {
    use super::*;
    #[test]
    fn human_navigation_can_follow_public_origins_without_extending_agent_scope() {
        let a = Url::parse("https://example.com/").unwrap();
        let b = Url::parse("https://example.org/").unwrap();
        let private = Url::parse("http://127.0.0.1:8123/").unwrap();
        let mut scope = Scope::new();
        scope.allow_public(a.as_str()).unwrap();
        assert_eq!(Access::Scoped(&scope).grant(&a), Ok(Grant::Public));
        assert_eq!(
            Access::Scoped(&scope).grant(&b),
            Err(FetchError::PermissionDenied)
        );
        assert_eq!(Access::UserPublic.grant(&b), Ok(Grant::Public));
        assert_eq!(
            Access::UserPublic.grant(&private),
            Err(FetchError::AddressForbidden)
        );
    }
    #[test]
    fn scheme_downgrade_and_redirect_credentials_are_never_permitted() {
        let from = Url::parse("https://example.com/").unwrap();
        assert_eq!(
            redirect_url(&from, "http://example.com/"),
            Err(FetchError::Downgrade)
        );
        assert_eq!(
            redirect_url(&from, "https://user:pw@example.com/"),
            Err(FetchError::CredentialsForbidden)
        );
        assert_eq!(
            redirect_url(&from, "//example.com/a#b").unwrap().as_str(),
            "https://example.com/a"
        );
    }
}

#[cfg(test)]
mod link_resolution_tests {
    use super::*;
    #[test]
    fn final_base_relative_and_public_policy() {
        let base = "https://example.com/a/b/index?old=1";
        assert_eq!(
            resolve_user_link(base, "../next?q=2"),
            Ok(LinkTarget::Fetch("https://example.com/a/next?q=2".into()))
        );
        assert_eq!(
            resolve_user_link(base, "//example.org/page"),
            Ok(LinkTarget::Fetch("https://example.org/page".into()))
        );
        assert_eq!(
            resolve_user_link(base, "?new=2"),
            Ok(LinkTarget::Fetch(
                "https://example.com/a/b/index?new=2".into()
            ))
        );
        for href in [
            "javascript:alert(1)",
            "file:///tmp/x",
            "data:text/plain,x",
            "local:home",
            "http://example.com/a",
            "https://127.0.0.1/x",
            "https://10.0.0.2/x",
            "https://[::1]/x",
            "https://localhost/x",
            "https://server.internal/x",
            "https://user:pw@example.com/x",
            "//127.0.0.1/x",
            "\\example.com/x",
            "https://example.com/a b",
            "https://example.com/a\n",
            "other#part",
        ] {
            assert!(resolve_user_link(base, href).is_err(), "accepted {href}")
        }
    }
    #[test]
    fn fragment_is_exact_same_document_and_scope_never_expands() {
        let base = "https://example.com/a";
        assert_eq!(
            resolve_user_link(base, "#caf%C3%A9"),
            Ok(LinkTarget::Fragment {
                address: "https://example.com/a#caf%C3%A9".into(),
                id: "caf\u{e9}".into()
            })
        );
        assert_eq!(
            resolve_user_link(base, "#"),
            Ok(LinkTarget::Fragment {
                address: "https://example.com/a#".into(),
                id: String::new()
            })
        );
        assert!(resolve_user_link(base, "#%FF").is_err());
        assert!(resolve_user_link(base, "#%00").is_err());
        let loopback = "http://127.0.0.1:12345/a";
        let mut s = Scope::new();
        s.allow_exact_loopback(loopback).unwrap();
        assert_eq!(
            resolve_scoped_link(&s, loopback, "/b"),
            Ok(LinkTarget::Fetch("http://127.0.0.1:12345/b".into()))
        );
        assert!(resolve_scoped_link(&s, loopback, "http://127.0.0.1:12346/b").is_err());
        assert!(resolve_user_link(loopback, "/b").is_err());
    }
}

#[cfg(test)]
mod tracker_tests {
    use super::*;
    use std::future::ready;

    fn complete() -> Hop {
        Hop::Complete {
            status: 200,
            media: Media {
                essence: Some("text/css".into()),
                charset: None,
                kind: ResourceKind::Css,
            },
            body: b"x{}".to_vec(),
        }
    }

    #[tokio::test]
    async fn actual_fetch_loop_denies_collectors_before_transport_for_every_context() {
        for input in [
            "https://google-analytics.com/collect?client_id=synthetic-secret",
            "https://WWW.GOOGLE-ANALYTICS.COM./pixel.png",
            "https://region1.google-analytics.com/style.css",
            "https://api.mixpanel.com/track",
            "https://api-js.mixpanel.com/track",
            "https://api-eu.mixpanel.com/track",
            "https://api-in.mixpanel.com/track",
            "https://api2.amplitude.com/2/httpapi",
            "https://API2.AMPLITUDE.COM./2/httpapi",
            "https://api.eu.amplitude.com/2/httpapi",
            "https://api.segment.io/v1/track",
            "https://events.eu1.segmentapis.com/v1/track",
            "https://browser-intake-datadoghq.com/api/v2/rum",
            "https://browser-intake-us3-datadoghq.com/api/v2/rum",
            "https://browser-intake-us5-datadoghq.com/api/v2/rum",
            "https://browser-intake-datadoghq.eu/api/v2/rum",
            "https://browser-intake-ap1-datadoghq.com/api/v2/rum",
            "https://browser-intake-ap2-datadoghq.com/api/v2/rum",
            "https://browser-intake-uk1-datadoghq.com/api/v2/rum",
        ] {
            let url = parse_url(input).unwrap();
            let mut scope = Scope::new();
            scope.allow_public(input).unwrap();
            for access in [Access::UserPublic, Access::Scoped(&scope)] {
                let mut calls = 0;
                let result = fetch_inner_with(access, url.clone(), Limits::default(), |_, _, _| {
                    calls += 1;
                    ready(Ok(complete()))
                })
                .await;
                assert_eq!(result.unwrap_err(), FetchError::TrackerBlocked);
                assert_eq!(calls, 0, "denied hop must not enter DNS/TCP/HTTP transport");
                assert!(
                    !FetchError::TrackerBlocked
                        .to_string()
                        .contains("synthetic-secret")
                );
            }
        }
    }

    #[tokio::test]
    async fn actual_fetch_loop_checks_redirects_and_allows_unlisted_assets() {
        let start = "https://example.com/start";
        let middle = "https://example.com/next";
        for blocked in [
            "https://google-analytics.com/pixel.png?client_id=synthetic-secret",
            "https://api2.amplitude.com/2/httpapi?client_id=synthetic-secret",
            "https://browser-intake-datadoghq.eu/api/v2/rum",
        ] {
            let mut scope = Scope::new();
            scope.allow_public(start).unwrap();
            scope.allow_public(blocked).unwrap();
            for access in [Access::UserPublic, Access::Scoped(&scope)] {
                let mut seen = Vec::new();
                let result = fetch_inner_with(
                    access,
                    parse_url(start).unwrap(),
                    Limits::default(),
                    |url, _, _| {
                        seen.push(url.to_string());
                        ready(Ok(Hop::Redirect(Ok(if url.as_str() == start {
                            middle
                        } else {
                            blocked
                        }
                        .into()))))
                    },
                )
                .await;
                assert_eq!(result.unwrap_err(), FetchError::TrackerBlocked);
                assert_eq!(seen, vec![start.to_owned(), middle.to_owned()]);
            }
        }
        for input in [
            "https://google-analytics.com.example.com/style.css",
            "https://notgoogle-analytics.com/logo.png",
            "https://api.mixpanel.com.example.com/image.webp",
            "https://analytics.google.com/analytics/web/",
            "https://analytics.amplitude.com/",
            "https://api.amplitude.com/",
            "https://cdn.amplitude.com/style.css",
            "https://app.datadoghq.com/",
            "https://cdn.segment.com/image.png",
            "https://sdk-configuration.browser-intake-datadoghq.com/config",
            "https://browser-intake-datadoghq.com.example.com/pixel.png",
            "https://child.api2.amplitude.com/image.png",
            "https://fonts.gstatic.com/font.woff2",
            "https://example.com/google-analytics.com?client_id=synthetic",
        ] {
            let mut scope = Scope::new();
            scope.allow_public(input).unwrap();
            let mut calls = 0;
            let resource = fetch_inner_with(
                Access::Scoped(&scope),
                parse_url(input).unwrap(),
                Limits::default(),
                |_, _, _| {
                    calls += 1;
                    ready(Ok(complete()))
                },
            )
            .await
            .unwrap();
            assert_eq!(calls, 1);
            assert_eq!(resource.final_url.as_str(), input);
        }
    }
    #[test]
    fn bounded_static_matcher_agrees_with_independent_linear_reference() {
        // Fixed canonical strings only, no parser/network or user data.
        assert_eq!(TRACKER_EXACT.len(), 15);
        assert_eq!(TRACKER_SUFFIX, ["google-analytics.com"]);
        assert!(TRACKER_EXACT.windows(2).all(|p| p[0] < p[1]));
        let long = format!(
            "{}.{}.{}.{}",
            "a".repeat(63),
            "b".repeat(63),
            "c".repeat(63),
            "d".repeat(61)
        );
        assert_eq!(long.len(), 253);
        let mut corpus = vec![
            long,
            "analytics.amplitude.com".to_owned(),
            "fonts.gstatic.com".to_owned(),
            "google-analytics.com".to_owned(),
            "x.y.google-analytics.com".to_owned(),
            "google-analytics.com.example.com".to_owned(),
            "evilgoogle-analytics.com".to_owned(),
        ];
        for &host in TRACKER_EXACT {
            corpus.extend([
                host.to_owned(),
                format!("x.{host}"),
                format!("{host}.example.com"),
            ]);
        }
        let reference = |host: &str| {
            TRACKER_EXACT.contains(&host)
                || TRACKER_SUFFIX.iter().any(|&zone| {
                    let labels: Vec<_> = host.split('.').collect();
                    let suffix: Vec<_> = zone.split('.').collect();
                    labels.ends_with(&suffix)
                })
        };
        let expected: Vec<_> = corpus.iter().map(|host| reference(host)).collect();
        let start = std::time::Instant::now();
        let mut denied = 0;
        for i in 0..100_000 {
            let at = i % corpus.len();
            let blocked = tracker_host_blocked(&corpus[at]);
            assert_eq!(blocked, expected[at]);
            denied += blocked as usize;
        }
        let elapsed = start.elapsed();
        assert_eq!(denied, 32_692);
        let static_bytes: usize = TRACKER_EXACT
            .iter()
            .chain(TRACKER_SUFFIX)
            .map(|s| s.len())
            .sum();
        assert_eq!(static_bytes, 386);
        eprintln!(
            "synthetic tracker classifications=100000 denied={denied} host-string-bytes={static_bytes} elapsed={elapsed:?}"
        );
    }

}
