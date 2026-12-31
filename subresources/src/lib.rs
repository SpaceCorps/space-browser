//! Explicit trusted-human static-document resource planning and bounded fetch.
//! No browser/agent ambient permission, recursive CSS imports, JS or renderer.
#![forbid(unsafe_code)]
use space_browser::html::{self, Attribute, NodeId, NodeKind, ScanMode};
use space_browser_network::{
    self as net, FetchError, LinkTarget, Origin, Resource, ResourceKind, Scope,
};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::{sync::watch, task::JoinSet, time::Instant};
const KIB: usize = 1024;
const MIB: usize = 1024 * KIB;
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub document_bytes: usize,
    pub dom_nodes: usize,
    pub entries: usize,
    pub references: usize,
    pub url_bytes: usize,
    pub css_bytes: usize,
    pub image_bytes: usize,
    pub total_body_bytes: usize,
    pub concurrency: usize,
    pub deadline: Duration,
    pub per_request: Duration,
    pub redirects: u8,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            document_bytes: 512 * KIB,
            dom_nodes: 8192,
            entries: 32,
            references: 256,
            url_bytes: 64 * KIB,
            css_bytes: 128 * KIB,
            image_bytes: 2 * MIB,
            total_body_bytes: 4 * MIB,
            concurrency: 4,
            deadline: Duration::from_secs(20),
            per_request: Duration::from_secs(8),
            redirects: 3,
        }
    }
}
impl Limits {
    fn validate(self) -> Result<Self, Error> {
        if self.document_bytes == 0
            || self.document_bytes > MIB
            || self.dom_nodes == 0
            || self.dom_nodes > 32768
            || self.entries == 0
            || self.entries > 128
            || self.references == 0
            || self.references > 4096
            || self.url_bytes == 0
            || self.url_bytes > 512 * KIB
            || self.css_bytes == 0
            || self.css_bytes > 512 * KIB
            || self.image_bytes == 0
            || self.image_bytes > 4 * MIB
            || self.total_body_bytes == 0
            || self.total_body_bytes > 16 * MIB
            || self.concurrency == 0
            || self.concurrency > 8
            || self.deadline.is_zero()
            || self.deadline > Duration::from_secs(60)
            || self.per_request.is_zero()
            || self.per_request > self.deadline
            || self.redirects > 5
        {
            return Err(Error::InvalidLimits);
        }
        Ok(self)
    }
    fn cap(self, k: Kind) -> usize {
        match k {
            Kind::Stylesheet => self.css_bytes,
            Kind::Image => self.image_bytes,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidLimits,
    InvalidDocument,
    Origin(FetchError),
    InvalidGeneration,
    Cancelled,
    Deadline,
    WorkerFailed,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "static subresources: {self:?}")
    }
}
impl std::error::Error for Error {}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DocumentKey {
    origin: Origin,
    frame: u64,
    navigation: u64,
}
impl DocumentKey {
    pub fn origin(&self) -> &Origin {
        &self.origin
    }
    pub fn frame(&self) -> u64 {
        self.frame
    }
    pub fn navigation(&self) -> u64 {
        self.navigation
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Kind {
    Stylesheet,
    Image,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ResourceId(u32);
impl ResourceId {
    pub fn index(self) -> u32 {
        self.0
    }
}
#[derive(Clone)]
pub struct Entry {
    id: ResourceId,
    kind: Kind,
    url: String,
    nodes: Vec<NodeId>,
}
impl Entry {
    pub fn id(&self) -> ResourceId {
        self.id
    }
    pub fn kind(&self) -> Kind {
        self.kind
    }
    pub fn requested_url(&self) -> &str {
        &self.url
    }
    pub fn nodes(&self) -> &[NodeId] {
        &self.nodes
    }
}
impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("nodes", &self.nodes)
            .finish_non_exhaustive()
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PlanStats {
    pub candidates: usize,
    pub accepted_references: usize,
    pub duplicate_references: usize,
    pub blocked: usize,
    pub capped: usize,
    pub url_bytes: usize,
}
/// Immutable plan with one private, exact-origin capability, never exposed to page or agent.
#[derive(Clone)]
pub struct Plan {
    key: DocumentKey,
    final_url: String,
    scope: Scope,
    entries: Vec<Entry>,
    stats: PlanStats,
    limits: Limits,
}
impl std::fmt::Debug for Plan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Plan")
            .field("key", &self.key)
            .field("entries", &self.entries)
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}
impl Plan {
    pub fn key(&self) -> &DocumentKey {
        &self.key
    }
    pub fn final_document_url(&self) -> &str {
        &self.final_url
    }
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
    pub fn stats(&self) -> PlanStats {
        self.stats
    }
    /// Call only from the trusted UI after a successful explicitly initiated
    /// public navigation. Parse the actual response bytes, not a supplied fake
    /// DOM or a document-controlled origin. This does not start any request.
    pub fn from_user_navigation(
        document: &Resource,
        frame: u64,
        navigation: u64,
        limits: Limits,
    ) -> Result<Self, Error> {
        let mut scope = Scope::new();
        let origin = scope
            .allow_public(document.final_url.as_str())
            .map_err(Error::Origin)?;
        Self::build(document, frame, navigation, limits, scope, origin)
    }
    /// Explicit fixture-only grant, unavailable to default production builds.
    #[cfg(any(test, feature = "trusted-loopback-fixture"))]
    pub fn from_loopback_fixture(
        document: &Resource,
        frame: u64,
        navigation: u64,
        limits: Limits,
    ) -> Result<Self, Error> {
        let mut scope = Scope::new();
        let origin = scope
            .allow_exact_loopback(document.final_url.as_str())
            .map_err(Error::Origin)?;
        Self::build(document, frame, navigation, limits, scope, origin)
    }
    fn build(
        document: &Resource,
        frame: u64,
        navigation: u64,
        limits: Limits,
        scope: Scope,
        origin: Origin,
    ) -> Result<Self, Error> {
        let limits = limits.validate()?;
        if frame == 0 || navigation == 0 {
            return Err(Error::InvalidGeneration);
        }
        if origin != document.origin
            || Origin::from_url(&document.final_url).ok().as_ref() != Some(&document.origin)
            || document.final_url.fragment().is_some()
            || !(200..300).contains(&document.status)
            || document.media.kind != ResourceKind::Html
            || document.media.essence.as_deref() != Some("text/html")
            || document.body.len() > limits.document_bytes
            || utf8_text(&document.media.charset, &document.body).is_err()
        {
            return Err(Error::InvalidDocument);
        }
        let doc = html::parse(
            &document.body,
            html::Limits {
                max_input_bytes: limits.document_bytes,
                max_token_bytes: 64 * KIB,
                max_attributes: 64,
                text_chunk_bytes: 8192,
                max_nodes: limits.dom_nodes,
                max_depth: 64,
                max_dom_bytes: 4 * MIB,
            },
            ScanMode::Auto,
        )
        .map_err(|_| Error::InvalidDocument)?;
        let mut result = Self {
            key: DocumentKey {
                origin,
                frame,
                navigation,
            },
            final_url: document.final_url.to_string(),
            scope,
            entries: Vec::new(),
            stats: PlanStats::default(),
            limits,
        };
        let mut indexes = BTreeMap::<(Kind, String), usize>::new();
        let mut excluded = vec![false; doc.nodes().len()];
        for (i, node) in doc.nodes().iter().enumerate() {
            let inherited = node.parent.is_some_and(|p| excluded[p.index() as usize]);
            let NodeKind::Element { name, attributes } = &node.kind else {
                excluded[i] = inherited;
                continue;
            };
            let excluded_here = inherited
                || matches!(
                    name.as_str(),
                    "script" | "style" | "template" | "noscript" | "iframe" | "object"
                )
                || attr(attributes, "hidden").is_some()
                || attr(attributes, "inert").is_some();
            excluded[i] = excluded_here;
            if excluded_here {
                continue;
            }
            let candidate = match name.as_str() {
                "link"
                    if attr(attributes, "rel")
                        .is_some_and(|r| r.trim().eq_ignore_ascii_case("stylesheet")) =>
                {
                    Some((Kind::Stylesheet, attr(attributes, "href")))
                }
                "img" => Some((Kind::Image, attr(attributes, "src"))),
                _ => None,
            };
            let Some((kind, href)) = candidate else {
                continue;
            };
            result.stats.candidates += 1;
            let supported = match kind {
                Kind::Stylesheet => {
                    attr(attributes, "disabled").is_none()
                        && attr(attributes, "media").is_none_or(|m| {
                            m.is_empty()
                                || m.eq_ignore_ascii_case("all")
                                || m.eq_ignore_ascii_case("screen")
                        })
                        && attr(attributes, "type")
                            .is_none_or(|t| t.is_empty() || t.eq_ignore_ascii_case("text/css"))
                }
                Kind::Image => {
                    !attr(attributes, "loading").is_some_and(|m| m.eq_ignore_ascii_case("lazy"))
                }
            };
            // No ignored SRI/CORS semantics, explicit alternate paths, script or imports.
            if !supported
                || attr(attributes, "integrity").is_some()
                || attr(attributes, "crossorigin").is_some()
            {
                result.stats.blocked += 1;
                continue;
            }
            let Some(href) = href else {
                result.stats.blocked += 1;
                continue;
            };
            // Scope contains only the exact final document origin. Applies the
            // same resolver/validation as native links without granting anything.
            let Ok(LinkTarget::Fetch(url)) =
                net::resolve_scoped_link(&result.scope, &result.final_url, href)
            else {
                result.stats.blocked += 1;
                continue;
            };
            if result.stats.accepted_references >= limits.references {
                result.stats.capped += 1;
                continue;
            }
            let node = NodeId::from_index(i as u32).ok_or(Error::InvalidDocument)?;
            if let Some(&j) = indexes.get(&(kind, url.clone())) {
                result.entries[j].nodes.push(node);
                result.stats.accepted_references += 1;
                result.stats.duplicate_references += 1;
                continue;
            }
            if result.entries.len() >= limits.entries
                || result.stats.url_bytes + url.len() > limits.url_bytes
            {
                result.stats.capped += 1;
                continue;
            }
            let id = ResourceId(result.entries.len() as u32);
            indexes.insert((kind, url.clone()), result.entries.len());
            result.stats.url_bytes += url.len();
            result.entries.push(Entry {
                id,
                kind,
                url,
                nodes: vec![node],
            });
            result.stats.accepted_references += 1;
        }
        Ok(result)
    }
}
fn attr<'a>(attrs: &'a [Attribute], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(name))
        .map(|a| a.value.as_str())
}
fn utf8_text<'a>(charset: &Option<String>, bytes: &'a [u8]) -> Result<&'a str, AssetError> {
    let cs = charset.as_deref().unwrap_or("utf-8");
    let ascii = cs.eq_ignore_ascii_case("ascii") || cs.eq_ignore_ascii_case("us-ascii");
    if !ascii && !cs.eq_ignore_ascii_case("utf-8") && !cs.eq_ignore_ascii_case("utf8") {
        return Err(AssetError::Charset);
    }
    if ascii && !bytes.is_ascii() {
        return Err(AssetError::Charset);
    }
    std::str::from_utf8(bytes).map_err(|_| AssetError::Charset)
}

static NEXT_GATE: AtomicU64 = AtomicU64::new(1);
#[derive(Clone, Debug, Eq, PartialEq)]
struct Ticket {
    key: DocumentKey,
    gate: u64,
    serial: u64,
}
/// Per-tab/document host authority. Starting a newer document immediately
/// cancels the old lease, and exact matching batches may be claimed only once.
pub struct GenerationGate {
    frame: u64,
    last_navigation: u64,
    serial: u64,
    gate: u64,
    active: Option<(Ticket, watch::Sender<bool>)>,
}
impl GenerationGate {
    pub fn new(frame: u64) -> Result<Self, Error> {
        if frame == 0 {
            return Err(Error::InvalidGeneration);
        }
        let gate = NEXT_GATE
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
            .map_err(|_| Error::InvalidGeneration)?;
        Ok(Self {
            frame,
            last_navigation: 0,
            serial: 0,
            gate,
            active: None,
        })
    }
    pub fn begin(&mut self, plan: &Plan) -> Result<Lease, Error> {
        if plan.key.frame != self.frame || plan.key.navigation <= self.last_navigation {
            return Err(Error::InvalidGeneration);
        }
        self.serial = self.serial.checked_add(1).ok_or(Error::InvalidGeneration)?;
        self.cancel();
        self.last_navigation = plan.key.navigation;
        let ticket = Ticket {
            key: plan.key.clone(),
            gate: self.gate,
            serial: self.serial,
        };
        let (tx, rx) = watch::channel(false);
        self.active = Some((ticket.clone(), tx));
        Ok(Lease { ticket, rx })
    }
    pub fn cancel(&mut self) {
        if let Some((_, tx)) = self.active.take() {
            let _ = tx.send(true);
        }
    }
    pub fn claim(&mut self, batch: &Batch) -> bool {
        if self
            .active
            .as_ref()
            .is_some_and(|(t, tx)| t == &batch.ticket && !*tx.borrow())
        {
            self.cancel();
            true
        } else {
            false
        }
    }
}
impl Drop for GenerationGate {
    fn drop(&mut self) {
        self.cancel()
    }
}
pub struct Lease {
    ticket: Ticket,
    rx: watch::Receiver<bool>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Webp,
}
impl ImageFormat {
    pub fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }
}
/// Typed transport- and signature-checked bytes only. Decode later with the
/// existing bounded raster decoder; not a claim that arbitrary bytes are pixels.
#[derive(Clone)]
pub struct RasterBytes {
    format: ImageFormat,
    bytes: Vec<u8>,
}
impl RasterBytes {
    pub fn format(&self) -> ImageFormat {
        self.format
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}
impl std::fmt::Debug for RasterBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RasterBytes")
            .field("format", &self.format)
            .field("byte_len", &self.bytes.len())
            .finish()
    }
}
pub enum Payload {
    Stylesheet(String),
    Raster(RasterBytes),
}
impl std::fmt::Debug for Payload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Stylesheet(t) => f
                .debug_struct("Stylesheet")
                .field("byte_len", &t.len())
                .finish(),
            Self::Raster(r) => std::fmt::Debug::fmt(r, f),
        }
    }
}
pub struct Asset {
    final_url: String,
    pub payload: Payload,
}
impl Asset {
    pub fn final_url(&self) -> &str {
        &self.final_url
    }
}
impl std::fmt::Debug for Asset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asset")
            .field("payload", &self.payload)
            .finish_non_exhaustive()
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AssetError {
    Network(FetchError),
    Origin,
    HttpStatus,
    Mime,
    Charset,
    Signature,
    Budget,
}
#[derive(Debug)]
pub struct Outcome {
    pub id: ResourceId,
    pub result: Result<Asset, AssetError>,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BatchStats {
    pub started: usize,
    pub max_in_flight: usize,
    pub received_body_bytes: usize,
    pub charged_body_bytes: usize,
    pub skipped_budget: usize,
    pub succeeded: usize,
}
#[derive(Debug)]
pub struct Batch {
    ticket: Ticket,
    outcomes: Vec<Outcome>,
    stats: BatchStats,
}
impl Batch {
    pub fn key(&self) -> &DocumentKey {
        &self.ticket.key
    }
    pub fn outcomes(&self) -> &[Outcome] {
        &self.outcomes
    }
    pub fn stats(&self) -> BatchStats {
        self.stats
    }
}
fn validate_asset(resource: Resource, origin: &Origin, kind: Kind) -> Result<Asset, AssetError> {
    if &resource.origin != origin
        || Origin::from_url(&resource.final_url).ok().as_ref() != Some(origin)
        || resource.final_url.fragment().is_some()
    {
        return Err(AssetError::Origin);
    }
    if !(200..300).contains(&resource.status) {
        return Err(AssetError::HttpStatus);
    }
    let final_url = resource.final_url.to_string();
    let payload = match kind {
        Kind::Stylesheet => {
            if resource.media.kind != ResourceKind::Css
                || resource.media.essence.as_deref() != Some("text/css")
            {
                return Err(AssetError::Mime);
            }
            let text = utf8_text(&resource.media.charset, &resource.body)?;
            Payload::Stylesheet(text.to_owned())
        }
        Kind::Image => {
            if resource.media.kind != ResourceKind::RasterImage {
                return Err(AssetError::Mime);
            }
            let format = match resource.media.essence.as_deref() {
                Some("image/png") => ImageFormat::Png,
                Some("image/jpeg") => ImageFormat::Jpeg,
                Some("image/webp") => ImageFormat::Webp,
                _ => return Err(AssetError::Mime),
            };
            let b = &resource.body;
            let matched = match format {
                ImageFormat::Png => b.starts_with(b"\x89PNG\r\n\x1a\n"),
                ImageFormat::Jpeg => b.starts_with(&[0xff, 0xd8, 0xff]),
                ImageFormat::Webp => {
                    b.len() >= 12 && b.starts_with(b"RIFF") && &b[8..12] == b"WEBP"
                }
            };
            if !matched {
                return Err(AssetError::Signature);
            }
            Payload::Raster(RasterBytes {
                format,
                bytes: resource.body,
            })
        }
    };
    Ok(Asset { final_url, payload })
}
/// At most one bounded batch per explicit plan lease. Reserve worst-case body
/// bytes before spawning; refund only known unused bytes after a successful
/// transport. Failed/partial transport charges its full reservation. Never
/// queue imports, CSS URLs or additional content-discovered requests.
pub async fn fetch_plan(plan: Plan, mut lease: Lease) -> Result<Batch, Error> {
    if lease.ticket.key != plan.key {
        return Err(Error::InvalidGeneration);
    }
    if *lease.rx.borrow() || lease.rx.has_changed().is_err() {
        return Err(Error::Cancelled);
    }
    let limits = plan.limits;
    let deadline = Instant::now() + limits.deadline;
    let mut remaining = limits.total_body_bytes;
    let mut next = 0usize;
    let mut tasks = JoinSet::new();
    let mut slots: Vec<Option<Outcome>> = (0..plan.entries.len()).map(|_| None).collect();
    let mut stats = BatchStats::default();
    while next < plan.entries.len() || !tasks.is_empty() {
        if *lease.rx.borrow() || lease.rx.has_changed().is_err() {
            tasks.abort_all();
            return Err(Error::Cancelled);
        }
        if Instant::now() >= deadline {
            tasks.abort_all();
            return Err(Error::Deadline);
        }
        while next < plan.entries.len() && tasks.len() < limits.concurrency && remaining > 0 {
            let entry = plan.entries[next].clone();
            next += 1;
            let reserve = limits.cap(entry.kind).min(remaining);
            remaining -= reserve;
            let total = limits
                .per_request
                .min(deadline.saturating_duration_since(Instant::now()));
            if total.is_zero() {
                tasks.abort_all();
                return Err(Error::Deadline);
            }
            let network_limits = net::Limits {
                body_bytes: reserve,
                redirects: limits.redirects,
                total,
                connect: total.min(Duration::from_secs(4)),
                read: total.min(Duration::from_secs(5)),
            };
            let scope = plan.scope.clone();
            let origin = plan.key.origin.clone();
            stats.started += 1;
            tasks.spawn(async move {
                let result = net::fetch(&scope, &entry.url, network_limits).await;
                match result {
                    Ok(r) => {
                        let actual = r.body.len();
                        (
                            entry.id,
                            reserve,
                            actual,
                            validate_asset(r, &origin, entry.kind),
                        )
                    }
                    Err(e) => (entry.id, reserve, reserve, Err(AssetError::Network(e))),
                }
            });
            stats.max_in_flight = stats.max_in_flight.max(tasks.len());
        }
        if tasks.is_empty() {
            while next < plan.entries.len() {
                let id = plan.entries[next].id;
                slots[next] = Some(Outcome {
                    id,
                    result: Err(AssetError::Budget),
                });
                next += 1;
                stats.skipped_budget += 1;
            }
            break;
        }
        tokio::select! {biased;
            _=lease.rx.changed()=>{tasks.abort_all();return Err(Error::Cancelled)},
            _=tokio::time::sleep_until(deadline)=>{tasks.abort_all();return Err(Error::Deadline)},
            completed=tasks.join_next()=>{let (id,reserve,actual,result)=completed.ok_or(Error::WorkerFailed)?.map_err(|_|Error::WorkerFailed)?;if actual > reserve { return Err(Error::WorkerFailed); }
                remaining += reserve - actual;
                stats.charged_body_bytes += actual;
                if !matches!(&result, Err(AssetError::Network(_))) { stats.received_body_bytes += actual; }
                if result.is_ok() { stats.succeeded += 1; }
                slots[id.index() as usize] = Some(Outcome { id, result });}
        }
    }
    if *lease.rx.borrow() || lease.rx.has_changed().is_err() {
        return Err(Error::Cancelled);
    }
    let outcomes = slots
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or(Error::WorkerFailed)?;
    Ok(Batch {
        ticket: lease.ticket,
        outcomes,
        stats,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
        sync::oneshot,
    };
    const PNG: &[u8] = include_bytes!("../../raster/fixtures/rgba.png");
    async fn request(client: &mut TcpStream) -> String {
        let mut bytes = Vec::new();
        while !bytes.windows(4).any(|s| s == b"\r\n\r\n") && bytes.len() < 8192 {
            let mut buf = [0; 512];
            let n = tokio::time::timeout(Duration::from_secs(2), client.read(&mut buf))
                .await
                .unwrap()
                .unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&buf[..n]);
        }
        let s = String::from_utf8(bytes).unwrap();
        let lower = s.to_ascii_lowercase();
        for forbidden in [
            "\r\ncookie:",
            "\r\nauthorization:",
            "\r\nproxy-authorization:",
            "\r\nreferer:",
        ] {
            assert!(!lower.contains(forbidden), "unexpected ambient header")
        }
        s.lines()
            .next()
            .unwrap()
            .split_ascii_whitespace()
            .nth(1)
            .unwrap()
            .to_owned()
    }
    async fn reply(client: &mut TcpStream, status: &str, mime: &str, extra: &str, body: &[u8]) {
        let header = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        client.write_all(header.as_bytes()).await.unwrap();
        let _ = client.write_all(body).await;
    }
    fn synthetic(address: &str, body: &str) -> Resource {
        let final_url = address.parse().unwrap();
        let origin = Origin::from_url(&final_url).unwrap();
        Resource {
            final_url,
            origin,
            status: 200,
            redirect_count: 0,
            media: net::Media {
                essence: Some("text/html".into()),
                charset: Some("utf-8".into()),
                kind: ResourceKind::Html,
            },
            body: body.as_bytes().to_vec(),
        }
    }
    #[tokio::test]
    async fn actual_redirected_document_plan_unique_css_image_and_raster_handoff() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let start = format!("{base}/start");
        const DOC: &str = r#"<html><head><base href='https://wrong.example/'><link rel='stylesheet' href='../style.css'><link rel='stylesheet' href='../style.css'><link rel='preload' href='/preload'><link rel='stylesheet' href='/integrity.css' integrity='sha256-x'><link rel='stylesheet' href='/print.css' media='print'><script src='/script.js'></script></head><body><img src='image.png' srcset='/alternate.png 2x'><img src='https://other.example/x.png'><img src='file:///tmp/x'><img src='/lazy.png' loading='lazy'><div hidden><img src='/hidden.png'></div><template><img src='/template.png'></template></body></html>"#;
        let server = tokio::spawn(async move {
            let mut seen = BTreeSet::new();
            for _ in 0..4 {
                let (mut client, _) =
                    tokio::time::timeout(Duration::from_secs(5), listener.accept())
                        .await
                        .unwrap()
                        .unwrap();
                let path = request(&mut client).await;
                assert!(seen.insert(path.clone()));
                match path.as_str(){"/start"=>reply(&mut client,"302 Found","text/html","Location: /dir/index\r\n",b"").await,"/dir/index"=>reply(&mut client,"200 OK","text/html; charset=utf-8","",DOC.as_bytes()).await,"/style.css"=>reply(&mut client,"200 OK","text/css; charset=utf-8","",b"@import url('/never.css'); body { color: red; background-image: url('/never.png'); }").await,"/dir/image.png"=>reply(&mut client,"200 OK","image/png","",PNG).await,_=>panic!("unexpected request {path}")}
            }
            assert_eq!(seen.len(), 4);
        });
        let mut scope = Scope::new();
        scope.allow_exact_loopback(&start).unwrap();
        let document = net::fetch(&scope, &start, net::Limits::default())
            .await
            .unwrap();
        assert_eq!(document.final_url.as_str(), format!("{base}/dir/index"));
        assert!(Plan::from_user_navigation(&document, 1, 1, Limits::default()).is_err());
        let plan = Plan::from_loopback_fixture(&document, 1, 1, Limits::default()).unwrap();
        assert_eq!(plan.entries().len(), 2);
        assert_eq!(plan.entries()[0].kind(), Kind::Stylesheet);
        assert_eq!(plan.entries()[0].nodes().len(), 2);
        assert_eq!(
            plan.entries()[0].requested_url(),
            format!("{base}/style.css")
        );
        assert_eq!(
            plan.entries()[1].requested_url(),
            format!("{base}/dir/image.png")
        );
        assert_eq!(plan.stats().duplicate_references, 1);
        assert!(plan.stats().blocked >= 3);
        let mut gate = GenerationGate::new(1).unwrap();
        let mut other = GenerationGate::new(1).unwrap();
        let _other_lease = other.begin(&plan).unwrap();
        let lease = gate.begin(&plan).unwrap();
        let batch = fetch_plan(plan, lease).await.unwrap();
        server.await.unwrap();
        assert_eq!(batch.stats().succeeded, 2);
        assert_eq!(batch.stats().started, 2);
        assert!(batch.stats().max_in_flight <= 4);
        assert!(!other.claim(&batch));
        assert!(gate.claim(&batch));
        assert!(!gate.claim(&batch));
        let mut stylesheet = false;
        let mut image = false;
        for outcome in batch.outcomes() {
            let asset = outcome.result.as_ref().unwrap();
            match &asset.payload {
                Payload::Stylesheet(text) => {
                    assert!(text.contains("@import"));
                    assert!(text.contains("color: red"));
                    let d = html::parse(DOC.as_bytes(), html::Limits::default(), ScanMode::Auto)
                        .unwrap();
                    let style = space_browser::css::compute(
                        &d,
                        &[text],
                        space_browser::css::Limits::default(),
                    )
                    .unwrap();
                    assert_eq!(
                        style.get(d.body(), space_browser::css::Property::Color),
                        Some("red")
                    );
                    stylesheet = true;
                }
                Payload::Raster(r) => {
                    assert_eq!(r.format(), ImageFormat::Png);
                    let decoded = space_browser_raster::decode_mime(
                        r.format().mime(),
                        r.bytes(),
                        space_browser_raster::Limits::default(),
                    )
                    .unwrap();
                    assert!(decoded.width() > 0 && decoded.height() > 0);
                    assert!(!decoded.rgba().is_empty());
                    image = true;
                }
            }
        }
        assert!(stylesheet && image);
    }
    #[tokio::test]
    async fn actual_transport_rejects_cross_origin_redirect_mime_charset_signature_and_status() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let other = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let other_url = format!("http://{}/leak", other.local_addr().unwrap());
        let base = format!("http://{}", listener.local_addr().unwrap());
        let plan=Plan::from_loopback_fixture(&synthetic(&format!("{base}/doc"),r#"<link rel='stylesheet' href='/redirect'><link rel='stylesheet' href='/script'><link rel='stylesheet' href='/charset'><img src='/signature'><img src='/missing'>"#),1,1,Limits::default()).unwrap();
        assert_eq!(plan.entries().len(), 5);
        let server = tokio::spawn(async move {
            for _ in 0..5 {
                let (mut c, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
                    .await
                    .unwrap()
                    .unwrap();
                match request(&mut c).await.as_str() {
                    "/redirect" => {
                        reply(
                            &mut c,
                            "302 Found",
                            "text/css",
                            &format!("Location: {other_url}\r\n"),
                            b"",
                        )
                        .await
                    }
                    "/script" => {
                        reply(&mut c, "200 OK", "application/javascript", "", b"secret()").await
                    }
                    "/charset" => {
                        reply(
                            &mut c,
                            "200 OK",
                            "text/css; charset=iso-8859-1",
                            "",
                            b"body{}",
                        )
                        .await
                    }
                    "/signature" => reply(&mut c, "200 OK", "image/png", "", b"not an image").await,
                    "/missing" => reply(&mut c, "404 Not Found", "image/png", "", PNG).await,
                    p => panic!("unexpected request {p}"),
                }
            }
        });
        let mut gate = GenerationGate::new(1).unwrap();
        let lease = gate.begin(&plan).unwrap();
        let batch = fetch_plan(plan, lease).await.unwrap();
        server.await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(100), other.accept())
                .await
                .is_err()
        );
        assert!(gate.claim(&batch));
        let got: Vec<_> = batch
            .outcomes()
            .iter()
            .map(|o| o.result.as_ref().unwrap_err().to_owned())
            .collect();
        assert!(matches!(
            got[0],
            AssetError::Network(FetchError::PermissionDenied | FetchError::CrossTrustRedirect)
        ));
        assert_eq!(
            &got[1..],
            &[
                AssetError::Mime,
                AssetError::Charset,
                AssetError::Signature,
                AssetError::HttpStatus
            ]
        );
        assert_eq!(batch.stats().succeeded, 0);
    }
    #[tokio::test]
    async fn reservations_bound_real_concurrent_bodies_and_policy_caps() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let html = (0..5)
            .map(|i| format!("<link rel='stylesheet' href='/{i}'>"))
            .collect::<String>();
        let limits = Limits {
            css_bytes: 80,
            total_body_bytes: 100,
            concurrency: 2,
            ..Limits::default()
        };
        let plan =
            Plan::from_loopback_fixture(&synthetic(&format!("{base}/doc"), &html), 1, 1, limits)
                .unwrap();
        let server = tokio::spawn(async move {
            let mut seen = BTreeSet::new();
            for _ in 0..3 {
                let (mut c, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
                    .await
                    .unwrap()
                    .unwrap();
                assert!(seen.insert(request(&mut c).await));
                reply(&mut c, "200 OK", "text/css", "", &[b' '; 60]).await;
            }
        });
        let mut gate = GenerationGate::new(1).unwrap();
        let lease = gate.begin(&plan).unwrap();
        let batch = fetch_plan(plan, lease).await.unwrap();
        server.await.unwrap();
        let s = batch.stats();
        assert_eq!(s.started, 3);
        assert_eq!(s.skipped_budget, 2);
        assert!(s.max_in_flight <= 2);
        assert_eq!(s.charged_body_bytes, 100);
        assert_eq!(s.received_body_bytes, 60);
        assert_eq!(s.succeeded, 1);
        let capped = Plan::from_user_navigation(
            &synthetic("https://example.com/doc", &html),
            2,
            1,
            Limits {
                entries: 2,
                references: 3,
                ..Limits::default()
            },
        )
        .unwrap();
        assert_eq!(capped.entries().len(), 2);
        assert_eq!(capped.stats().capped, 3);
        assert!(matches!(
            Plan::from_user_navigation(
                &synthetic("https://127.0.0.1/doc", &html),
                1,
                1,
                Limits::default()
            ),
            Err(Error::Origin(_))
        ));
    }
    #[tokio::test]
    async fn new_generation_cancels_actual_inflight_body_and_denies_stale_claim() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (hit_tx, hit_rx) = oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut c, _) = listener.accept().await.unwrap();
            assert_eq!(request(&mut c).await, "/slow");
            c.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nContent-Length: 100\r\nConnection: close\r\n\r\n").await.unwrap();
            hit_tx.send(()).unwrap();
            tokio::time::sleep(Duration::from_secs(10)).await;
        });
        let document = synthetic(
            &format!("{base}/doc"),
            "<link rel='stylesheet' href='/slow'>",
        );
        let old = Plan::from_loopback_fixture(&document, 1, 1, Limits::default()).unwrap();
        let new = Plan::from_loopback_fixture(&document, 1, 2, Limits::default()).unwrap();
        let mut gate = GenerationGate::new(1).unwrap();
        let lease = gate.begin(&old).unwrap();
        let stale = old.clone();
        let pending = tokio::spawn(fetch_plan(old, lease));
        tokio::time::timeout(Duration::from_secs(5), hit_rx)
            .await
            .unwrap()
            .unwrap();
        let newer = gate.begin(&new).unwrap();
        assert!(matches!(
            tokio::time::timeout(Duration::from_secs(1), pending)
                .await
                .unwrap()
                .unwrap(),
            Err(Error::Cancelled)
        ));
        assert!(matches!(gate.begin(&stale), Err(Error::InvalidGeneration)));
        gate.cancel();
        assert!(matches!(
            fetch_plan(new, newer).await,
            Err(Error::Cancelled)
        ));
        server.abort();
    }
    #[tokio::test]
    async fn actual_wall_deadline_bounds_stalled_body_and_empty_plan_is_one_use() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut c, _) = listener.accept().await.unwrap();
            let _ = request(&mut c).await;
            c.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nContent-Length: 100\r\nConnection: close\r\n\r\n").await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        let limits = Limits {
            deadline: Duration::from_millis(150),
            per_request: Duration::from_millis(150),
            ..Limits::default()
        };
        let plan = Plan::from_loopback_fixture(
            &synthetic(
                &format!("{base}/doc"),
                "<link rel='stylesheet' href='/stall'>",
            ),
            1,
            1,
            limits,
        )
        .unwrap();
        let mut gate = GenerationGate::new(1).unwrap();
        let lease = gate.begin(&plan).unwrap();
        let started = Instant::now();
        let result = fetch_plan(plan, lease).await;
        assert!(started.elapsed() < Duration::from_secs(2));
        match result {
            Err(Error::Deadline) => {}
            Ok(batch) => assert_eq!(batch.stats().succeeded, 0),
            other => panic!("unexpected deadline result {other:?}"),
        };
        server.abort();
        let empty = Plan::from_user_navigation(
            &synthetic("https://example.com/doc", "<p>No resources</p>"),
            1,
            2,
            Limits::default(),
        )
        .unwrap();
        let lease = gate.begin(&empty).unwrap();
        let batch = fetch_plan(empty, lease).await.unwrap();
        assert!(batch.outcomes().is_empty());
        assert!(gate.claim(&batch));
        assert!(!gate.claim(&batch));
    }
}
