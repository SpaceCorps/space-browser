//! Bounded Android host bridge: trusted local fixture and fetched inert HTML/text bytes.
use space_browser::{css, html, image_fit, layout};
use std::{cell::Cell, ffi::c_void};
mod isolated_decode;

pub const MAX_PACKET: usize = 1024 * 1024;
pub const MAX_DOCUMENT: usize = 512 * 1024;
const MAX_CSS_SHEETS: usize = 2;
const MAX_CSS_BYTES: usize = 64 * 1024;
const MAX_CSS_PACKET: usize = 4 + MAX_CSS_SHEETS * (8 + MAX_CSS_BYTES);
const MAX_PLAN: usize = 4 + MAX_CSS_SHEETS * (8 + MAX_HREF);
const MAX_COMMANDS: usize = 4096;
const MAX_LINKS: usize = 256;
const MAX_HREF: usize = 2048;
const MAX_EXTENT: u32 = 32_000;
const IMAGE_FIT_VERSION: u32 = 6;
const ROUNDED_VERSION: u32 = 7;
const MAX_ROUNDED_BACKGROUNDS: usize = 256;
const ROUNDED_ENTRY_BYTES: usize = 36;
const MAX_ROUNDED_AXIS: u32 = 2048;
const MAX_ROUNDED_AREA: u64 = 1024 * 1024;
const IMAGE_FIT_BYTES: usize = 12;
const HEADER_BYTES: usize = 40;
const MAX_IMAGE_CANDIDATES: usize = 16;
const MAGIC: u32 = 0x5342_4131;
const REMOTE: u32 = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Page {
    Home = 1,
    Layout = 2,
    Guide = 3,
}
impl Page {
    fn from_id(id: u32) -> Option<Self> {
        match id {
            1 => Some(Self::Home),
            2 => Some(Self::Layout),
            3 => Some(Self::Guide),
            _ => None,
        }
    }
    fn html(self) -> &'static [u8] {
        match self {
            Self::Home => include_bytes!("../fixtures/home.html"),
            Self::Layout => include_bytes!("../fixtures/layout.html"),
            Self::Guide => include_bytes!("../fixtures/guide.html"),
        }
    }
    fn address(value: &str) -> Option<Self> {
        match value {
            "local:home" => Some(Self::Home),
            "local:layout" => Some(Self::Layout),
            "local:guide" => Some(Self::Guide),
            _ => None,
        }
    }
}

/// Resolve only a painted node's anchor ancestry. The Java transport owns URL/DNS/TLS policy.
/// Remote links are inert strings until an explicit human action; no form/event/script execution.
fn anchor(
    doc: &html::Document,
    node: html::NodeId,
    remote: bool,
    base_restricted: bool,
) -> Option<&str> {
    let mut at = node;
    let mut found = None;
    for _ in 0..doc.nodes().len() {
        let current = doc.node(at)?;
        if let html::NodeKind::Element { name, attributes } = &current.kind {
            if attributes.iter().any(|a| a.name.starts_with("on")) {
                return None;
            }
            if name == "a" {
                if found.is_some()
                    || attributes.iter().any(|a| {
                        a.name == "download"
                            || (a.name == "target"
                                && !a.value.is_empty()
                                && !a.value.eq_ignore_ascii_case("_self"))
                    })
                {
                    return None;
                }
                let href = attributes.iter().find(|a| a.name == "href")?.value.trim();
                if href.is_empty() || href.len() > MAX_HREF || href.chars().any(|c| c.is_control())
                {
                    return None;
                }
                if remote {
                    if base_restricted
                        && !href
                            .get(..8)
                            .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
                    {
                        return None;
                    }
                    // For a remote document, only relative references or explicit HTTPS. Never local app routes.
                    let first = href.split(['/', '?', '#']).next().unwrap_or("");
                    if first.contains(':')
                        && !href
                            .get(..8)
                            .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
                    {
                        return None;
                    }
                } else if Page::address(href).is_none()
                    && !href
                        .get(..8)
                        .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
                {
                    return None;
                }
                found = Some(href);
            }
        }
        match current.parent {
            Some(p) => at = p,
            None => return found,
        }
    }
    None
}
fn rgba(color: layout::Color) -> u32 {
    u32::from_be_bytes([color.3, color.0, color.1, color.2])
}
fn word(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_le_bytes());
}
fn pack_link(links: &mut Vec<String>, href: Option<&str>) -> u32 {
    let Some(href) = href else {
        return 0;
    };
    if let Some(i) = links.iter().position(|v| v == href) {
        return i as u32 + 1;
    }
    if links.len() >= MAX_LINKS {
        return 0;
    }
    links.push(href.to_owned());
    links.len() as u32
}
fn plain_document(text: &str) -> Result<String, &'static str> {
    let mut out = String::from(
        "<!doctype html><html><head><style>body{margin:12px;color:#172333}pre{white-space:pre-wrap;font-size:16px;line-height:24px}</style></head><body><pre>",
    );
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\0' => return Err("invalid plain text"),
            _ => out.push(c),
        }
        if out.len() > 2 * 1024 * 1024 {
            return Err("plain text limit");
        }
    }
    out.push_str("</pre></body></html>");
    Ok(out)
}
/// Local fixtures use the same actual parser, cascade and layout as bounded remote documents.
pub fn render(
    page: Page,
    width: u32,
    height: u32,
    measure: &dyn layout::TextMeasure,
) -> Result<Vec<u8>, &'static str> {
    render_document(page as u32, page.html(), width, height, measure, &[])
}
/// Bytes are fetched/verified by the platform host; Rust never initiates I/O or executes scripts.
pub fn render_remote(
    input: &[u8],
    plain: bool,
    width: u32,
    height: u32,
    measure: &dyn layout::TextMeasure,
) -> Result<Vec<u8>, &'static str> {
    render_remote_with_css(input, plain, width, height, measure, &[])
}
pub fn render_remote_with_css(
    input: &[u8],
    plain: bool,
    width: u32,
    height: u32,
    measure: &dyn layout::TextMeasure,
    sheets: &[u8],
) -> Result<Vec<u8>, &'static str> {
    if input.is_empty() || input.len() > MAX_DOCUMENT {
        return Err("document size limit");
    }
    let text = std::str::from_utf8(input).map_err(|_| "document encoding")?;
    if plain {
        let escaped = plain_document(text)?;
        if !sheets.is_empty() {
            return Err("plain stylesheet");
        }
        render_document(REMOTE, escaped.as_bytes(), width, height, measure, &[])
    } else {
        render_document(REMOTE, input, width, height, measure, sheets)
    }
}
fn parse_document(input: &[u8]) -> Result<html::Document, &'static str> {
    html::parse(
        input,
        html::Limits {
            max_input_bytes: 2 * 1024 * 1024,
            max_token_bytes: 64 * 1024,
            max_attributes: 128,
            text_chunk_bytes: 4096,
            max_nodes: 8192,
            max_dom_bytes: 4 * 1024 * 1024,
            max_depth: 96,
        },
        html::ScanMode::Auto,
    )
    .map_err(|_| "parse limit")
}
fn attribute<'a>(attributes: &'a [html::Attribute], key: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(key))
        .map(|a| a.value.as_str())
}
/// Exact parsed head link nodes only; no regex/second parser and no requests from Rust.
/// Any base or CSP meta disables automatic CSS until full policy interpretation is supported.
fn candidates(doc: &html::Document) -> Vec<(html::NodeId, &str)> {
    if doc.nodes().iter().any(|node| matches!(&node.kind, html::NodeKind::Element {name,attributes} if (name=="base" && attribute(attributes,"href").is_some()) || (name=="meta" && attribute(attributes,"http-equiv").is_some_and(|v| v.trim().eq_ignore_ascii_case("content-security-policy")||v.trim().eq_ignore_ascii_case("content-security-policy-report-only"))))) { return Vec::new(); }
    doc.nodes()
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            let html::NodeKind::Element { name, attributes } = &n.kind else {
                return None;
            };
            let attr = |k| attribute(attributes, k);
            if name != "link"
                || n.parent != Some(doc.head())
                || !attr("rel").is_some_and(|r| r.trim().eq_ignore_ascii_case("stylesheet"))
                || ["disabled", "integrity", "title"]
                    .iter()
                    .any(|k| attr(k).is_some())
                || !css::anonymous_stylesheet_attribute(attr("crossorigin"))
                || attr("media").is_some_and(|m| {
                    !m.is_empty()
                        && !m.eq_ignore_ascii_case("all")
                        && !m.eq_ignore_ascii_case("screen")
                })
                || attr("type")
                    .is_some_and(|t| !t.is_empty() && !t.eq_ignore_ascii_case("text/css"))
            {
                return None;
            }
            let href = attr("href")?.trim();
            if href.is_empty() || href.len() > MAX_HREF || href.chars().any(|c| c.is_control()) {
                return None;
            }
            Some((html::NodeId::from_index(i as u32)?, href))
        })
        .take(MAX_CSS_SHEETS)
        .collect()
}
pub fn stylesheet_plan(input: &[u8]) -> Result<Vec<u8>, &'static str> {
    if input.is_empty() || input.len() > MAX_DOCUMENT {
        return Err("document size limit");
    }
    let doc = parse_document(input)?;
    let links = candidates(&doc);
    let mut result = Vec::new();
    word(&mut result, links.len() as u32);
    for (node, href) in links {
        word(&mut result, node.index());
        word(&mut result, href.len() as u32);
        result.extend(href.as_bytes());
    }
    Ok(result)
}
fn read_word(bytes: &mut &[u8]) -> Result<u32, &'static str> {
    let (a, b) = bytes.split_at_checked(4).ok_or("stylesheet framing")?;
    *bytes = b;
    Ok(u32::from_le_bytes(
        a.try_into().map_err(|_| "stylesheet framing")?,
    ))
}
fn decode_sheets<'a>(
    doc: &html::Document,
    mut bytes: &'a [u8],
) -> Result<Vec<css::LinkedStylesheet<'a>>, &'static str> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if bytes.len() > MAX_CSS_PACKET {
        return Err("stylesheet packet limit");
    }
    let count = read_word(&mut bytes)? as usize;
    if count > MAX_CSS_SHEETS {
        return Err("stylesheet count");
    }
    let links = candidates(doc);
    let mut result = Vec::new();
    let mut last = None;
    for _ in 0..count {
        let node = html::NodeId::from_index(read_word(&mut bytes)?).ok_or("stylesheet id")?;
        let len = read_word(&mut bytes)? as usize;
        if len == 0
            || len > MAX_CSS_BYTES
            || last.is_some_and(|p| p >= node)
            || !links.iter().any(|(id, _)| *id == node)
        {
            return Err("stylesheet identity");
        }
        let (text, rest) = bytes.split_at_checked(len).ok_or("stylesheet framing")?;
        bytes = rest;
        last = Some(node);
        result.push(css::LinkedStylesheet {
            node,
            text: std::str::from_utf8(text).map_err(|_| "stylesheet utf8")?,
        });
    }
    if !bytes.is_empty() {
        return Err("stylesheet trailing bytes");
    }
    Ok(result)
}
/// Only an actual painted img can be a host resource candidate. No network
/// authority is granted here; the host checks the committed document origin.
fn image_candidate<'a>(
    doc: &'a html::Document,
    style: &dyn layout::StyleSource,
    node: html::NodeId,
) -> Option<&'a str> {
    let n = doc.node(node)?;
    let html::NodeKind::Element { name, attributes } = &n.kind else {
        return None;
    };
    if name != "img"
        || [
            "srcset",
            "sizes",
            "integrity",
            "crossorigin",
            "referrerpolicy",
            "usemap",
            "ismap",
        ]
        .iter()
        .any(|a| attribute(attributes, a).is_some())
    {
        return None;
    }
    let url = attribute(attributes, "src")?.trim();
    if url.is_empty() || url.len() > MAX_HREF || url.chars().any(|c| c.is_control()) {
        return None;
    }
    // Conservative restrictions for unsupported picture/visibility/opacity
    // and author-hidden content even if the existing layout drew a placeholder.
    let mut at = Some(node);
    for _ in 0..96 {
        let Some(id) = at else { return Some(url) };
        let entry = doc.node(id)?;
        let position = style.value(id, "position");
        let bad_position = !matches!(position, None | Some("static" | "relative"))
            || (position == Some("relative")
                && ["top", "right", "bottom", "left"]
                    .into_iter()
                    .any(|p| !matches!(style.value(id, p), None | Some("auto" | "0" | "0px"))))
            || !matches!(style.value(id, "z-index"), None | Some("auto"));
        let overflow = ["overflow-x", "overflow-y"]
            .into_iter()
            .any(|p| !matches!(style.value(id, p), None | Some("visible")));
        let ambiguous_clip = overflow
            && (id == node
                || !matches!(
                    style.value(id, "display"),
                    Some("block" | "flex" | "grid" | "list-item")
                ));
        if bad_position || ambiguous_clip {
            return None;
        }
        if let html::NodeKind::Element { name, attributes } = &entry.kind
            && (matches!(name.as_str(), "picture" | "template" | "noscript")
                || attribute(attributes, "hidden").is_some()
                || attribute(attributes, "aria-hidden")
                    .is_some_and(|v| v.eq_ignore_ascii_case("true"))
                || style
                    .value(id, "visibility")
                    .is_some_and(|v| v != "visible")
                || style.value(id, "opacity").is_some_and(|v| v != "1")
                || style.value(id, "display").is_some_and(|v| v == "none"))
        {
            return None;
        }
        at = entry.parent;
    }
    None
}
/// Packet v6 (v5 header dimensions retained): magic, version, page, viewport width/height, page height, command count, link count,
/// flags (bit0 author CSS fell back, bit1 relative links disabled because of base URL, bits2-3 linked CSS count accepted by cascade, bit4 unsupported positioning fallback, bit5 partial inline box layout, bit6 unsupported gradient text), actual bounded page width. Kind5 is actual gradient text, descriptor of four little-endian f64 line endpoints, u32 count then bounded offset/ARGB stop pairs before UTF-8.  Commands use 1-based link table IDs; length-prefixed UTF-8 links follow. Kind 4 is a candidate image placeholder with three u32 fit/position words before the inert source string instead of alt; at most 16, never a request by itself.
fn render_document(
    page: u32,
    input: &[u8],
    width: u32,
    height: u32,
    measure: &dyn layout::TextMeasure,
    sheets: &[u8],
) -> Result<Vec<u8>, &'static str> {
    if !(160..=1600).contains(&width) || !(64..=1600).contains(&height) {
        return Err("viewport limit");
    }
    let remote = page == REMOTE;
    let doc = parse_document(input)?;
    // Until validated base-URL resolution is implemented, never reinterpret a relative link from a page that declares a base.
    let base_restricted = remote && doc.nodes().iter().any(|node| matches!(&node.kind, html::NodeKind::Element { name, attributes } if name == "base" && attributes.iter().any(|a| a.name == "href")));
    let limits = css::Limits {
        max_source_bytes: 128 * 1024,
        max_styles: 8192,
        max_match_work: 2_000_000,
        max_rules: 4096,
        max_selectors: 8192,
        max_declarations: 16384,
        max_value_bytes: 512 * 1024,
        ..Default::default()
    };
    let linked = decode_sheets(&doc, sheets)?;
    let style = css::compute_linked_with_viewport(
        &doc,
        &linked,
        limits,
        css::MediaViewport { width, height },
    );
    // Large or unsupported author sheets must not turn a readable static document into a blank page.
    // The host indicates fallback explicitly; local fixtures retain strict CSS correctness.
    let (source, fallback): (&dyn layout::StyleSource, bool) = match &style {
        Ok(s) => (s, false),
        Err(_) if remote => (&layout::Unstyled, true),
        Err(_) => return Err("style limit"),
    };
    let list = layout::layout_with_measurer(
        &doc,
        source,
        layout::Viewport { width, height },
        layout::Limits {
            max_nodes: 8192,
            max_depth: 96,
            max_draw_items: MAX_COMMANDS,
            max_text_bytes: 256 * 1024,
            max_retained_bytes: MAX_PACKET,
            max_extent: MAX_EXTENT,
        },
        measure,
    )
    .map_err(|_| "layout limit")?;
    if list.page_size().height > MAX_EXTENT
        || list.page_size().width > MAX_EXTENT
        || list.commands().len() > MAX_COMMANDS
    {
        return Err("page limit");
    }
    if !list.commands().iter().any(|c| {
        matches!(
            c.kind,
            layout::DrawKind::Text { .. } | layout::DrawKind::GradientText { .. }
        )
    }) {
        return Err("no supported page text");
    }
    let mut out = Vec::with_capacity(HEADER_BYTES);
    let mut links = if remote {
        Vec::new()
    } else {
        vec![
            "local:home".into(),
            "local:layout".into(),
            "local:guide".into(),
        ]
    };
    for v in [
        MAGIC,
        IMAGE_FIT_VERSION,
        page,
        width,
        height,
        list.page_size().height,
        list.commands().len() as u32,
        0,
        u32::from(fallback)
            | (u32::from(base_restricted) << 1)
            | (if fallback { 0 } else { linked.len() as u32 } << 2)
            | (u32::from(list.stats().unsupported_positioning > 0) << 4)
            | (u32::from(list.stats().unsupported_inline_boxes > 0) << 5)
            | (u32::from(list.stats().unsupported_gradient_text > 0) << 6),
        list.page_size().width,
    ] {
        word(&mut out, v);
    }
    let image_policy = remote && !fallback && !base_restricted && !list.stats().image_clip_limit && !doc.nodes().iter().any(|n| matches!(&n.kind, html::NodeKind::Element {name,attributes} if name == "meta" && attribute(attributes,"http-equiv").is_some_and(|v| v.trim().eq_ignore_ascii_case("content-security-policy") || v.trim().eq_ignore_ascii_case("content-security-policy-report-only"))));
    let mut image_count = 0;
    let mut image_checks = 0;
    for (index, command) in list.commands().iter().enumerate() {
        let (kind, color, size, content) = match command.kind {
            layout::DrawKind::Fill(c) => (1, rgba(c), 0, ""),
            layout::DrawKind::Text {
                content,
                color,
                font_px,
            } => (
                2,
                rgba(color),
                font_px,
                list.text(content).ok_or("text range")?,
            ),
            layout::DrawKind::GradientText {
                content, font_px, ..
            } => (
                5,
                0xffffffff,
                font_px,
                list.text(content).ok_or("gradient text range")?,
            ),
            layout::DrawKind::ImagePlaceholder {
                alt, clip_proven, ..
            } => {
                let candidate = (image_policy
                    && clip_proven
                    && image_count < MAX_IMAGE_CANDIDATES
                    && image_checks < MAX_IMAGE_CANDIDATES
                    && command.rect.width > 0
                    && command.rect.height > 0)
                    .then(|| {
                        image_checks += 1;
                        image_candidate(&doc, source, command.node)
                    })
                    .flatten();
                if let Some(url) = candidate.filter(|_| {
                    let r = command.rect;
                    list.commands()[index + 1..].iter().all(|later| {
                        let q = later.rect;
                        q.width == 0
                            || q.height == 0
                            || r.x + r.width as i32 <= q.x
                            || q.x + q.width as i32 <= r.x
                            || r.y + r.height as i32 <= q.y
                            || q.y + q.height as i32 <= r.y
                    })
                }) {
                    image_count += 1;
                    (4, 0xffcbd5e1, 0, url)
                } else {
                    (3, 0xffcbd5e1, 0, list.text(alt).ok_or("image range")?)
                }
            }
        };
        let gradient = if let layout::DrawKind::GradientText { owner, .. } = command.kind {
            Some(list.gradient(owner).ok_or("missing gradient geometry")?)
        } else {
            None
        };
        let image_mapping = match command.kind {
            layout::DrawKind::ImagePlaceholder { fit, position, .. } if kind == 4 => {
                let mode = match fit {
                    image_fit::Fit::Fill => 0,
                    image_fit::Fit::Contain => 1,
                    image_fit::Fit::Cover => 2,
                };
                let (x, y) = position.millionths();
                Some([mode, x, y])
            }
            _ => None,
        };
        let extra = gradient.map_or(0, |g| 36 + 8 * g.ramp.stops().len())
            + image_mapping.map_or(0, |_| IMAGE_FIT_BYTES);
        if out
            .len()
            .saturating_add(36)
            .saturating_add(content.len())
            .saturating_add(extra)
            > MAX_PACKET
            || content.len() > 4096
        {
            return Err("packet limit");
        }
        let r = command.rect;
        let link = pack_link(
            &mut links,
            anchor(&doc, command.node, remote, base_restricted),
        );
        for v in [
            kind,
            r.x as u32,
            r.y as u32,
            r.width,
            r.height,
            color,
            size,
            link,
            (content.len() + extra) as u32,
        ] {
            word(&mut out, v);
        }
        if let Some(g) = gradient {
            for coord in [
                g.line.start[0],
                g.line.start[1],
                g.line.end[0],
                g.line.end[1],
            ] {
                out.extend_from_slice(&coord.to_le_bytes());
            }
            word(&mut out, g.ramp.stops().len() as u32);
            for stop in g.ramp.stops() {
                let [r, green, b, a] = stop.rgba;
                word(&mut out, stop.offset);
                word(&mut out, rgba(layout::Color(r, green, b, a)));
            }
        }
        if let Some(fields) = image_mapping {
            for field in fields {
                word(&mut out, field);
            }
        }
        out.extend_from_slice(content.as_bytes());
    }
    out[28..32].copy_from_slice(&(links.len() as u32).to_le_bytes());
    for href in links {
        if out.len().saturating_add(4).saturating_add(href.len()) > MAX_PACKET {
            return Err("link packet limit");
        }
        word(&mut out, href.len() as u32);
        out.extend_from_slice(href.as_bytes());
    }
    append_rounded_backgrounds(&mut out, &list, MAX_PACKET);
    Ok(out)
}

// The complete ordinary v6 packet (including links) is already valid.
// Optional paint-only metadata never causes an otherwise valid page to fail.
fn append_rounded_backgrounds(out: &mut Vec<u8>, list: &layout::DisplayList, limit: usize) {
    let rows = (limit.saturating_sub(out.len()).saturating_sub(4) / ROUNDED_ENTRY_BYTES)
        .min(MAX_ROUNDED_BACKGROUNDS);
    if rows == 0 {
        return;
    }
    let mut entries = list
        .commands()
        .iter()
        .enumerate()
        .filter_map(|(index, command)| {
            list.rounded_background(command)
                .filter(|rounded| {
                    let r = rounded.rect;
                    r.width <= MAX_ROUNDED_AXIS
                        && r.height <= MAX_ROUNDED_AXIS
                        && u64::from(r.width) * u64::from(r.height) <= MAX_ROUNDED_AREA
                })
                .map(|rounded| (index, rounded.shape.radii_subpixels()))
        })
        .take(rows)
        .peekable();
    if entries.peek().is_none()
        || out
            .try_reserve_exact(4 + rows * ROUNDED_ENTRY_BYTES)
            .is_err()
    {
        return;
    }
    let offset = out.len();
    word(out, 0);
    let mut count = 0u32;
    for (index, radii) in entries {
        word(out, index as u32);
        for radius in radii.into_iter().flatten() {
            word(out, radius);
        }
        count += 1;
    }
    out[offset..offset + 4].copy_from_slice(&count.to_le_bytes());
    out[4..8].copy_from_slice(&ROUNDED_VERSION.to_le_bytes());
}

type Measure = unsafe extern "C" fn(*mut c_void, *const u8, usize, u32) -> i32;
struct HostMeasure {
    callback: Measure,
    context: *mut c_void,
    calls: Cell<u32>,
}
impl layout::TextMeasure for HostMeasure {
    fn width(&self, text: &str, font_px: u32) -> Result<u32, layout::Error> {
        let calls = self.calls.get();
        if calls >= 50_000 {
            return Err(layout::Error::Limit("host measure calls"));
        }
        self.calls.set(calls + 1);
        // SAFETY: bridge supplies synchronous callback and live context; Rust owns the text.
        let width = unsafe { (self.callback)(self.context, text.as_ptr(), text.len(), font_px) };
        if !(0..=12000).contains(&width) {
            return Err(layout::Error::Limit("host measure"));
        }
        Ok(width as u32)
    }
}
fn write_result(
    result: Result<Result<Vec<u8>, &'static str>, Box<dyn std::any::Any + Send>>,
    out: *mut u8,
    capacity: usize,
) -> usize {
    let Ok(Ok(packet)) = result else {
        return 0;
    };
    if packet.len() > capacity {
        return 0;
    }
    // SAFETY: both public FFI callers validate their output capacity and require a writable nonoverlapping buffer.
    unsafe {
        std::ptr::copy_nonoverlapping(packet.as_ptr(), out, packet.len());
    }
    packet.len()
}
/// Writes a complete local packet or zero. No pointer is retained across the call.
/// # Safety
/// `out` must point to `capacity` writable bytes, not overlapping Rust state;
/// callback/context must remain valid synchronously, and cannot unwind into Rust.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_android_render(
    page: u32,
    width: u32,
    height: u32,
    callback: Option<Measure>,
    context: *mut c_void,
    out: *mut u8,
    capacity: usize,
) -> usize {
    let Some(page) = Page::from_id(page) else {
        return 0;
    };
    let Some(callback) = callback else {
        return 0;
    };
    if out.is_null() || capacity == 0 || capacity > MAX_PACKET {
        return 0;
    }
    write_result(
        std::panic::catch_unwind(|| {
            render(
                page,
                width,
                height,
                &HostMeasure {
                    callback,
                    context,
                    calls: Cell::new(0),
                },
            )
        }),
        out,
        capacity,
    )
}
/// Writes a complete remote static packet or zero. Input bytes are borrowed only synchronously.
/// # Safety
/// `input` must point to `length` readable bytes, `out` to `capacity` writable nonoverlapping bytes;
/// callback/context must remain valid synchronously and cannot unwind into Rust.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_android_render_remote(
    input: *const u8,
    length: usize,
    plain: u32,
    width: u32,
    height: u32,
    callback: Option<Measure>,
    context: *mut c_void,
    out: *mut u8,
    capacity: usize,
) -> usize {
    let Some(callback) = callback else {
        return 0;
    };
    if input.is_null()
        || length == 0
        || length > MAX_DOCUMENT
        || plain > 1
        || out.is_null()
        || capacity == 0
        || capacity > MAX_PACKET
    {
        return 0;
    }
    // SAFETY: input pointer/length contract is enforced by the C bridge and bounded above.
    let input = unsafe { std::slice::from_raw_parts(input, length) };
    write_result(
        std::panic::catch_unwind(|| {
            render_remote(
                input,
                plain == 1,
                width,
                height,
                &HostMeasure {
                    callback,
                    context,
                    calls: Cell::new(0),
                },
            )
        }),
        out,
        capacity,
    )
}

/// # Safety
/// Input and output valid, nonoverlapping for supplied bounded lengths; no pointer retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_android_stylesheet_plan(
    input: *const u8,
    length: usize,
    out: *mut u8,
    capacity: usize,
) -> usize {
    if input.is_null()
        || length == 0
        || length > MAX_DOCUMENT
        || out.is_null()
        || capacity == 0
        || capacity > MAX_PLAN
    {
        return 0;
    }
    // SAFETY: checked lengths and caller contract.
    let input = unsafe { std::slice::from_raw_parts(input, length) };
    write_result(
        std::panic::catch_unwind(|| stylesheet_plan(input)),
        out,
        capacity,
    )
}
/// # Safety
/// Input/sheets/out valid and nonoverlapping; callback/context synchronous and cannot unwind.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_android_render_remote_css(
    input: *const u8,
    length: usize,
    plain: u32,
    width: u32,
    height: u32,
    sheets: *const u8,
    sheet_length: usize,
    callback: Option<Measure>,
    context: *mut c_void,
    out: *mut u8,
    capacity: usize,
) -> usize {
    let Some(callback) = callback else { return 0 };
    if input.is_null()
        || length == 0
        || length > MAX_DOCUMENT
        || plain > 1
        || out.is_null()
        || capacity == 0
        || capacity > MAX_PACKET
        || sheet_length > MAX_CSS_PACKET
        || (sheet_length > 0 && sheets.is_null())
    {
        return 0;
    }
    // SAFETY: checked lengths + caller contract. Empty slices do not borrow null.
    let input = unsafe { std::slice::from_raw_parts(input, length) };
    let sheets = if sheet_length == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(sheets, sheet_length) }
    };
    write_result(
        std::panic::catch_unwind(|| {
            render_remote_with_css(
                input,
                plain == 1,
                width,
                height,
                &HostMeasure {
                    callback,
                    context,
                    calls: Cell::new(0),
                },
                sheets,
            )
        }),
        out,
        capacity,
    )
}

/// Map only the actual retained (at most 512×512) bitmap dimensions to its
/// existing CSS command box. The fixed eight doubles contain source then
/// destination edges, not pixels or resource authority. No allocation or I/O.
///
/// # Safety
/// `out` must point to exactly eight writable nonoverlapping f64 values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_android_image_mapping(
    sw: u32,
    sh: u32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    mode: u32,
    px: u32,
    py: u32,
    out: *mut f64,
    capacity: usize,
) -> usize {
    if out.is_null()
        || capacity != 8
        || !(1..=512).contains(&sw)
        || !(1..=512).contains(&sh)
        || x.unsigned_abs() > MAX_EXTENT
        || y.unsigned_abs() > MAX_EXTENT
        || !(1..=MAX_EXTENT).contains(&width)
        || !(1..=MAX_EXTENT).contains(&height)
    {
        return 0;
    }
    let fit = match mode {
        0 => image_fit::Fit::Fill,
        1 => image_fit::Fit::Contain,
        2 => image_fit::Fit::Cover,
        _ => return 0,
    };
    let Some(position) = image_fit::Position::from_millionths(px, py) else {
        return 0;
    };
    let rect = layout::Rect {
        x,
        y,
        width,
        height,
    };
    let Ok(Ok(Some(map))) =
        std::panic::catch_unwind(|| image_fit::map(sw, sh, rect, rect, fit, position))
    else {
        return 0;
    };
    let edges = [
        map.source.left,
        map.source.top,
        map.source.right,
        map.source.bottom,
        map.destination.left,
        map.destination.top,
        map.destination.right,
        map.destination.bottom,
    ];
    // SAFETY: caller provides the fixed bounded writable buffer.
    unsafe { std::ptr::copy_nonoverlapping(edges.as_ptr(), out, edges.len()) };
    edges.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Measure;
    impl layout::TextMeasure for Measure {
        fn width(&self, text: &str, px: u32) -> Result<u32, layout::Error> {
            Ok(text.chars().count() as u32 * px / 2)
        }
    }
    fn read(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }
    fn parse(packet: &[u8]) -> Vec<(u32, u32, String)> {
        assert_eq!(read(packet, 0), MAGIC);
        assert!(matches!(
            read(packet, 4),
            IMAGE_FIT_VERSION | ROUNDED_VERSION
        ));
        let mut at = HEADER_BYTES;
        let mut commands = Vec::new();
        for _ in 0..read(packet, 24) {
            let len = read(packet, at + 32) as usize;
            let kind = read(packet, at);
            let extra = if kind == 5 {
                36 + 8 * read(packet, at + 36 + 32) as usize
            } else if kind == 4 {
                IMAGE_FIT_BYTES
            } else {
                0
            };
            commands.push((
                kind,
                read(packet, at + 28),
                String::from_utf8(packet[at + 36 + extra..at + 36 + len].to_vec()).unwrap(),
            ));
            at += 36 + len;
        }
        for _ in 0..read(packet, 28) {
            let len = read(packet, at) as usize;
            at += 4 + len;
        }
        assert_rounded_tail(packet, at);
        commands
    }
    fn assert_rounded_tail(packet: &[u8], at: usize) {
        if read(packet, 4) == ROUNDED_VERSION {
            let count = read(packet, at) as usize;
            assert!((1..=MAX_ROUNDED_BACKGROUNDS).contains(&count));
            assert_eq!(at + 4 + count * ROUNDED_ENTRY_BYTES, packet.len());
        } else {
            assert_eq!(at, packet.len());
        }
    }

    #[test]
    fn actual_rounded_tail_preserves_v6_commands_links_and_image_mapping() {
        let page = br#"<style>body{margin:0}div{width:20px;height:20px}#round{background:red;border-radius:10px}#square{background:blue;border-radius:1rem}</style><div id=round></div><div id=square></div><p><a href='/next'>Link</a></p><img src='/allowed.webp' width='80' height='40' style='object-fit:cover'>"#;
        let plain = br#"<style>body{margin:0}div{width:20px;height:20px}#round{background:red}#square{background:blue;border-radius:1rem}</style><div id=round></div><div id=square></div><p><a href='/next'>Link</a></p><img src='/allowed.webp' width='80' height='40' style='object-fit:cover'>"#;
        let packet = render_remote(page, false, 360, 600, &Measure).unwrap();
        let old = render_remote(plain, false, 360, 600, &Measure).unwrap();
        assert_eq!(read(&old, 4), IMAGE_FIT_VERSION);
        assert_eq!(read(&packet, 4), ROUNDED_VERSION);
        assert_eq!(&packet[..4], &old[..4]);
        assert_eq!(&packet[8..old.len()], &old[8..]);
        assert_eq!(parse(&packet), parse(&old));
        assert_eq!(links(&packet), links(&old));
        assert_eq!(read(&packet, old.len()), 1);
        assert_eq!(packet.len(), old.len() + 4 + ROUNDED_ENTRY_BYTES);
        let index = read(&packet, old.len() + 4);
        let mut at = HEADER_BYTES;
        for _ in 0..index {
            at += 36 + read(&packet, at + 32) as usize;
        }
        assert_eq!(read(&packet, at), 1);
        assert_eq!(read(&packet, at + 20), 0xffff0000);
        for offset in (old.len() + 8..packet.len()).step_by(4) {
            assert_eq!(read(&packet, offset), 10 * 256);
        }
        assert!(
            parse(&packet)
                .iter()
                .any(|(kind, _, text)| *kind == 4 && text == "/allowed.webp")
        );
        let doc = parse_document(page).unwrap();
        let style = css::compute_linked_with_viewport(
            &doc,
            &[],
            css::Limits::default(),
            css::MediaViewport {
                width: 360,
                height: 600,
            },
        )
        .unwrap();
        let list = layout::layout_with_measurer(
            &doc,
            &style,
            layout::Viewport {
                width: 360,
                height: 600,
            },
            layout::Limits::default(),
            &Measure,
        )
        .unwrap();
        let mut bounded = old.clone();
        let exact = old.len() + 4 + ROUNDED_ENTRY_BYTES;
        append_rounded_backgrounds(&mut bounded, &list, exact - 1);
        assert_eq!(bounded, old);
        append_rounded_backgrounds(&mut bounded, &list, exact);
        assert_eq!(bounded, packet);
        let large = br#"<div style='width:2100px;height:20px;background:red;border-radius:10px'></div><p>Fixture</p>"#;
        let large = render_remote(large, false, 360, 600, &Measure).unwrap();
        assert_eq!(read(&large, 4), IMAGE_FIT_VERSION);
        let mut at = HEADER_BYTES;
        let mut wide_fill = false;
        for _ in 0..read(&large, 24) {
            if read(&large, at) == 1 && read(&large, at + 20) == 0xffff0000 {
                wide_fill = read(&large, at + 12) == 2100;
            }
            at += 36 + read(&large, at + 32) as usize;
        }
        assert!(wide_fill, "large box retains its actual rectangle");
    }

    #[test]
    fn image_fit_packet_and_mapping_use_actual_bounded_dimensions() {
        let page = br#"<p>text</p><img src='/allowed.webp' width='80' height='40' style='object-fit:cover;object-position:30% 45%'>"#;
        let packet = render_remote(page, false, 360, 600, &Measure).unwrap();
        let mut at = HEADER_BYTES;
        let mut found = false;
        for _ in 0..read(&packet, 24) {
            let len = read(&packet, at + 32) as usize;
            if read(&packet, at) == 4 {
                assert_eq!(read(&packet, at + 36), 2);
                assert_eq!(read(&packet, at + 40), 300_000);
                assert_eq!(read(&packet, at + 44), 450_000);
                assert_eq!(
                    &packet[at + 36 + IMAGE_FIT_BYTES..at + 36 + len],
                    b"/allowed.webp"
                );
                found = true;
            }
            at += 36 + len;
        }
        assert!(found);
        let mut output = [0.0; 8];
        // Real retained bitmap 2×2, not the pre-scale authored dimensions.
        let mapped = unsafe {
            sb_android_image_mapping(
                2,
                2,
                10,
                10,
                8,
                4,
                1,
                500_000,
                500_000,
                output.as_mut_ptr(),
                output.len(),
            )
        };
        assert_eq!(mapped, 8);
        assert_eq!(output, [0.0, 0.0, 2.0, 2.0, 12.0, 10.0, 16.0, 14.0]);
        for (sw, mode, px) in [(0, 1, 0), (513, 1, 0), (2, 3, 0), (2, 1, 1_000_001)] {
            let mut denied = [99.0; 8];
            assert_eq!(
                unsafe {
                    sb_android_image_mapping(
                        sw,
                        2,
                        10,
                        10,
                        8,
                        4,
                        mode,
                        px,
                        0,
                        denied.as_mut_ptr(),
                        denied.len(),
                    )
                },
                0
            );
            assert_eq!(denied, [99.0; 8]);
        }
    }

    #[test]
    fn image_candidates_are_bounded_and_only_for_rendered_eligible_images() {
        let page=br#"<p>text</p><img src='/allowed.webp' width='50' height='20'><img hidden src='/hidden.png'><img style='display:none' src='/none.png'><img style='visibility:hidden' src='/invisible.png'><div style='opacity:0'><img src='/transparent.png'></div><picture><img src='/picture.png'></picture><img srcset='alternative.webp 1x' src='/set.png'><img crossorigin src='/cross.png'><img integrity='bad' src='/integrity.png'><img src='/zero.png' width='0' height='0'>"#;
        let packet = render_remote(page, false, 360, 600, &Measure).unwrap();
        let candidates: Vec<_> = parse(&packet)
            .into_iter()
            .filter(|(k, _, _)| *k == 4)
            .map(|(_, _, s)| s)
            .collect();
        assert_eq!(candidates, ["/allowed.webp"]);
        for source in [br#"<meta http-equiv='Content-Security-Policy' content='img-src none'><p>text</p><img src='/blocked.png'>"#.as_slice(),br#"<base href='https://example.com'><p>text</p><img src='/blocked.png'>"#.as_slice()] {
            assert!(parse(&render_remote(source,false,360,600,&Measure).unwrap()).into_iter().all(|(k,_,_)|k!=4));
        }
        let mut many = String::from("<p>text</p>");
        for i in 0..32 {
            many.push_str(&format!("<img src='/img{i}.png'>"));
        }
        assert_eq!(
            parse(&render_remote(many.as_bytes(), false, 360, 600, &Measure).unwrap())
                .into_iter()
                .filter(|(k, _, _)| *k == 4)
                .count(),
            MAX_IMAGE_CANDIDATES
        );
    }
    #[test]
    fn actual_gradient_text_packet_contains_typed_owner_line_and_stops() {
        let html=br#"<p>Normal <a href='https://example.com/next'><span style='background:linear-gradient(100deg,#123456 0%,#57d6a0 45%,#daeeff 100%);-webkit-background-clip:text;background-clip:text;color:transparent'>bright words</span></a> end</p>"#;
        let packet = render_remote(html, false, 360, 600, &Measure).unwrap();
        let runs = parse(&packet)
            .into_iter()
            .filter(|(k, _, _)| *k == 5)
            .map(|(_, _, s)| s)
            .collect::<String>();
        assert_eq!(runs, "bright words");
        assert_eq!(read(&packet, 32) & 64, 0);
        let mut at = HEADER_BYTES;
        let mut descriptors = Vec::new();
        for _ in 0..read(&packet, 24) {
            let len = read(&packet, at + 32) as usize;
            if read(&packet, at) == 5 {
                assert!(
                    read(&packet, at + 28) > 0,
                    "gradient glyph retains real anchor"
                );
                let p = at + 36;
                assert_eq!(read(&packet, p + 32), 3);
                assert_eq!(read(&packet, p + 36), 0);
                assert_eq!(read(&packet, p + 40), 0xff123456);
                assert_eq!(read(&packet, p + 44), 45000);
                assert_eq!(read(&packet, p + 48), 0xff57d6a0);
                assert_eq!(read(&packet, p + 52), 100000);
                assert_eq!(read(&packet, p + 56), 0xffdaeeff);
                descriptors.push(packet[p..p + 60].to_vec());
            }
            at += 36 + len;
        }
        assert!(!descriptors.is_empty() && descriptors.iter().all(|d| *d == descriptors[0]));
    }
    #[test]
    fn raster_candidate_requires_normal_position_proven_clip_and_no_later_overlap() {
        let page=br#"<p>text</p><div style='position:relative;overflow:hidden;background:#eee'><img src='/contained.webp' width='50' height='20'></div><div style='position:relative;top:10px'><img src='/shift.png'></div><div style='position:fixed'><img src='/fixed.png'></div><div style='height:10px;overflow:hidden'><img src='/clipped.png' height='200'></div><div style='overflow:hidden;width:10px'><img src='/overflow.png' width='30'></div>"#;
        let candidates = |source: &[u8]| {
            parse(&render_remote(source, false, 360, 600, &Measure).unwrap())
                .into_iter()
                .filter(|(k, _, _)| *k == 4)
                .map(|(_, _, s)| s)
                .collect::<Vec<_>>()
        };
        assert_eq!(candidates(page), ["/contained.webp"]);
        let occluded=br#"<p>text</p><div style='position:relative'><img src='/behind.png' width='40' height='40'><div style='position:absolute;left:0;top:0;width:40px;height:40px;background:red'></div></div>"#;
        assert!(candidates(occluded).is_empty());
    }
    #[test]
    fn native_inline_button_preserves_real_background_text_and_link_identity() {
        let html=br#"<body style='margin:0;background:#141312'><a href='https://example.com/next' style='display:inline-flex;padding:4px 12px;min-height:44px;background:#00cc92;color:black;align-items:center;gap:8px'>Explore <svg width='16' height='16' aria-hidden='true'><path d='M1 1L4 4'/></svg></a></body>"#;
        let packet = render_remote(html, false, 360, 600, &Measure).unwrap();
        assert_eq!(
            read(&packet, 32) & 32,
            32,
            "unsupported decorative vector is explicit"
        );
        let (mut at, mut fill, mut text) = (HEADER_BYTES, None, None);
        for i in 0..read(&packet, 24) {
            let len = read(&packet, at + 32) as usize;
            if read(&packet, at) == 1 && read(&packet, at + 20) == 0xff00cc92 {
                assert!(read(&packet, at + 12) > 40 && read(&packet, at + 16) >= 44);
                fill = Some((i, read(&packet, at + 28)));
            }
            if read(&packet, at) == 2 && &packet[at + 36..at + 36 + len] == b"Explore" {
                assert_eq!(read(&packet, at + 20), 0xff000000);
                text = Some((i, read(&packet, at + 28)));
            }
            at += 36 + len;
        }
        let (fill, text) = (fill.unwrap(), text.unwrap());
        assert!(
            fill.0 < text.0 && fill.1 > 0 && fill.1 == text.1,
            "paint, text and hit destination must be one actual anchor"
        );
    }
    #[test]
    fn native_absolute_paint_and_explicit_partial_positioning_receipt() {
        let html=br#"<body style='margin:0'><div style='position:relative;isolation:isolate;width:100px;padding:10px'><canvas style='position:absolute;inset:0;z-index:-1;background:red'></canvas><p style='height:20px'>Real heading</p></div><div style='position:fixed;left:0;top:0'>Unsupported</div>"#;
        let packet = render_remote(html, false, 360, 600, &Measure).unwrap();
        assert_eq!(read(&packet, 32) & 16, 16);
        let mut at = HEADER_BYTES;
        let mut red = None;
        let mut heading = None;
        for i in 0..read(&packet, 24) {
            let len = read(&packet, at + 32) as usize;
            if read(&packet, at) == 1 && read(&packet, at + 20) == 0xffff0000 {
                red = Some(i);
                assert_eq!(read(&packet, at + 12), 120);
            }
            if read(&packet, at) == 2 && &packet[at + 36..at + 36 + len] == b"Real heading" {
                heading = Some(i);
                assert!(read(&packet, at + 8) < 40);
            }
            at += 36 + len;
        }
        assert!(red.unwrap() < heading.unwrap());
    }
    #[test]
    fn linked_stylesheet_plan_identity_and_actual_native_paint() {
        let html=br#"<html><head><style>p{color:#111111}</style><link rel='stylesheet' href='site.css'><link rel='stylesheet' href='skip.css' integrity='sha256-x'><link rel='stylesheet' href='print.css' media='print'></head><body><p>Styled body</p></body></html>"#;
        let plan = stylesheet_plan(html).unwrap();
        assert_eq!(read(&plan, 0), 1);
        let id = read(&plan, 4);
        assert_eq!(&plan[12..], b"site.css");
        let mut sheets = Vec::new();
        word(&mut sheets, 1);
        word(&mut sheets, id);
        let text = b"p{color:#123456}";
        word(&mut sheets, text.len() as u32);
        sheets.extend(text);
        let packet = render_remote_with_css(html, false, 360, 600, &Measure, &sheets).unwrap();
        assert_eq!(
            (read(&packet, 32) >> 2) & 3,
            1,
            "linked sheet accepted by actual cascade"
        );
        assert_ne!(
            packet,
            render_remote(html, false, 360, 600, &Measure).unwrap()
        );
        let mut at = HEADER_BYTES;
        let mut colored = false;
        for _ in 0..read(&packet, 24) {
            let len = read(&packet, at + 32) as usize;
            if read(&packet, at) == 2 && read(&packet, at + 20) == 0xff123456 {
                colored = true;
            }
            at += 36 + len;
        }
        assert!(
            colored,
            "linked CSS must affect actual native display color"
        );
        let mut bad = sheets.clone();
        bad[4..8].copy_from_slice(&0u32.to_le_bytes());
        assert!(render_remote_with_css(html, false, 360, 600, &Measure, &bad).is_err());
        for blocked in [b"<head><base href='https://other.invalid/'><link rel='stylesheet' href='ok.css'></head>".as_slice(),br#"<head><meta http-equiv='Content-Security-Policy' content="style-src 'none'"><link rel='stylesheet' href='ok.css'></head>"#]{assert_eq!(stylesheet_plan(blocked).unwrap(),[0,0,0,0]);}
    }
    #[test]
    fn anonymous_link_policy_keeps_existing_resource_guards() {
        for attribute in ["crossorigin", "crossorigin=''", "crossorigin='ANONYMOUS'"] {
            let html =
                format!("<head><link rel=stylesheet href=style.css {attribute}></head><p>Text</p>");
            let plan = stylesheet_plan(html.as_bytes()).unwrap();
            assert_eq!(read(&plan, 0), 1);
            let mut sheets = Vec::new();
            word(&mut sheets, 1);
            word(&mut sheets, read(&plan, 4));
            let text = b"p{color:#123456}";
            word(&mut sheets, text.len() as u32);
            sheets.extend(text);
            let packet =
                render_remote_with_css(html.as_bytes(), false, 360, 600, &Measure, &sheets)
                    .unwrap();
            assert_eq!((read(&packet, 32) >> 2) & 3, 1);
        }
        for attribute in [
            "crossorigin='use-credentials'",
            "crossorigin='unknown'",
            "crossorigin=' anonymous '",
            "crossorigin integrity='sha256-x'",
            "crossorigin disabled",
            "crossorigin title='alternate'",
            "crossorigin media='print'",
        ] {
            let html =
                format!("<head><link rel=stylesheet href=style.css {attribute}></head><p>Text</p>");
            assert_eq!(stylesheet_plan(html.as_bytes()).unwrap(), [0, 0, 0, 0]);
        }
        for policy in [
            "<base href='/other/'>",
            "<meta http-equiv='Content-Security-Policy' content=\"style-src 'none'\">",
            "<meta http-equiv='Content-Security-Policy-Report-Only' content=\"style-src 'none'\">",
        ] {
            let html =
                format!("<head>{policy}<link rel=stylesheet href=style.css crossorigin></head>");
            assert_eq!(stylesheet_plan(html.as_bytes()).unwrap(), [0, 0, 0, 0]);
        }
    }
    #[test]
    fn linked_css_exact_64_kib_boundary() {
        let html = b"<head><link rel=stylesheet href=style.css></head><p>Text</p>";
        let id = read(&stylesheet_plan(html).unwrap(), 4);
        let mut text = b"p{color:#123456}/*".to_vec();
        text.resize(MAX_CSS_BYTES - 2, b' ');
        text.extend(b"*/");
        let mut packet = Vec::new();
        word(&mut packet, 1);
        word(&mut packet, id);
        word(&mut packet, text.len() as u32);
        packet.extend(&text);
        let rendered = render_remote_with_css(html, false, 360, 600, &Measure, &packet).unwrap();
        assert_eq!((read(&rendered, 32) >> 2) & 3, 1);
        packet[8..12].copy_from_slice(&((MAX_CSS_BYTES + 1) as u32).to_le_bytes());
        packet.push(b' ');
        assert_eq!(
            render_remote_with_css(html, false, 360, 600, &Measure, &packet).unwrap_err(),
            "stylesheet identity"
        );
        let two = b"<head><link rel=stylesheet href=a.css><link rel=stylesheet href=b.css></head><p>Text</p>";
        let plan = stylesheet_plan(two).unwrap();
        let next = 12 + read(&plan, 8) as usize;
        assert_eq!(read(&plan, 0), 2);
        let mut both = Vec::new();
        word(&mut both, 2);
        for id in [read(&plan, 4), read(&plan, next)] {
            word(&mut both, id);
            word(&mut both, text.len() as u32);
            both.extend(&text);
        }
        assert_eq!(both.len(), MAX_CSS_PACKET);
        let rendered = render_remote_with_css(two, false, 360, 600, &Measure, &both).unwrap();
        assert_eq!((read(&rendered, 32) >> 2) & 3, 2);
        both.push(b' ');
        assert_eq!(
            render_remote_with_css(two, false, 360, 600, &Measure, &both).unwrap_err(),
            "stylesheet packet limit"
        );
    }
    #[test]
    fn actual_engine_emits_text_and_local_links_for_three_pages() {
        for page in [Page::Home, Page::Layout, Page::Guide] {
            let b = render(page, 360, 600, &Measure).unwrap();
            let cmds = parse(&b);
            assert!(cmds.iter().any(|(kind, _, s)| *kind == 2 && !s.is_empty()));
            assert!(cmds.iter().any(|(_, link, _)| *link > 0 && *link <= 3));
            assert!(read(&b, 20) >= 600);
            assert_eq!(render(page, 360, 600, &Measure).unwrap(), b);
        }
    }
    #[test]
    fn overflow_width_is_distinct_from_media_viewport_and_link_geometry() {
        let source = br#"<style>body{margin:0}p{font-size:12px}@media (max-width:500px){p{font-size:22px}}</style><div style='width:1200px;background:#345678'><p style='margin-left:850px'><a href='/next'>Wide panel link</a></p></div>"#;
        let packet = render_remote(source, false, 411, 587, &Measure).unwrap();
        assert_eq!(read(&packet, 8), REMOTE);
        assert_eq!(read(&packet, 12), 411);
        assert_eq!(read(&packet, 16), 587);
        assert_eq!(read(&packet, 36), 1200);
        let mut at = HEADER_BYTES;
        let mut painted = String::new();
        for _ in 0..read(&packet, 24) {
            let len = read(&packet, at + 32) as usize;
            if read(&packet, at) == 2 && read(&packet, at + 28) != 0 {
                assert!(read(&packet, at + 4) >= 850);
                assert_eq!(read(&packet, at + 24), 22);
                painted.push_str(std::str::from_utf8(&packet[at + 36..at + 36 + len]).unwrap());
            }
            at += 36 + len;
        }
        assert_eq!(
            painted.split_whitespace().collect::<String>(),
            "Widepanellink"
        );
        assert_eq!(links(&packet), vec!["/next"]);
        // The bundled local page used by the emulator gate has its unique
        // guide link wholly outside the initial mobile viewport but above fold.
        let local = render(Page::Layout, 411, 587, &Measure).unwrap();
        assert!(read(&local, 36) >= 1200);
        let mut at = HEADER_BYTES;
        let mut guide = false;
        for _ in 0..read(&local, 24) {
            let len = read(&local, at + 32) as usize;
            if read(&local, at) == 2 && read(&local, at + 28) == Page::Guide as u32 {
                assert!(read(&local, at + 4) >= 850);
                assert!(read(&local, at + 8) + read(&local, at + 16) < 587);
                guide = true;
            }
            at += 36 + len;
        }
        assert!(guide);
    }

    #[test]
    fn actual_remote_packet_has_author_canvas_and_readable_foreground() {
        let html=br#"<style>:root{--paper:#171513;--ink:#f4f2ee}html{background:var(--paper)}body{margin:0;background:var(--paper);color:var(--ink)}</style><h1>Harbor directory</h1><p>Read the guide</p>"#;
        let packet = render_remote(html, false, 360, 600, &Measure).unwrap();
        let mut at = HEADER_BYTES;
        assert_eq!(read(&packet, at), 1);
        assert_eq!(read(&packet, at + 4), 0);
        assert_eq!(read(&packet, at + 8), 0);
        assert_eq!(read(&packet, at + 12), 360);
        assert!(read(&packet, at + 16) >= 600);
        assert_eq!(read(&packet, at + 20), 0xff171513);
        let mut text = 0;
        for _ in 0..read(&packet, 24) {
            let len = read(&packet, at + 32) as usize;
            if read(&packet, at) == 2 {
                assert_eq!(read(&packet, at + 20), 0xfff4f2ee);
                text += 1;
            }
            at += 36 + len;
        }
        assert!(text >= 2);
    }
    #[test]
    fn actual_remote_packet_uses_responsive_media_width() {
        let html=br#"<style>p{font-size:12px}@media (max-width:400px){p{font-size:22px}}</style><p>Responsive text</p>"#;
        for (width, expected) in [(360, 22), (768, 12)] {
            let packet = render_remote(html, false, width, 600, &Measure).unwrap();
            let mut at = HEADER_BYTES;
            let mut found = false;
            for _ in 0..read(&packet, 24) {
                let len = read(&packet, at + 32) as usize;
                if read(&packet, at) == 2 {
                    assert_eq!(read(&packet, at + 24), expected);
                    found = true;
                }
                at += 36 + len;
            }
            assert!(found);
        }
    }
    #[test]
    fn actual_linked_range_query_changes_mobile_navigation_paint() {
        let html = br#"<head><link rel=stylesheet href=style.css crossorigin></head><nav class=desktop>Desktop navigation</nav><nav class=mobile>Mobile menu</nav><p>Responsive heading</p>"#;
        let plan = stylesheet_plan(html).unwrap();
        let text = b".desktop{display:block}.mobile{display:none}p{font-size:12px}@media (width<=900px){.desktop{display:none}.mobile{display:block}}@media (width<=620px){p{font-size:22px}}@media (width>=981px) and (width<=1180px){p{font-size:18px}}";
        let mut sheets = Vec::new();
        word(&mut sheets, 1);
        word(&mut sheets, read(&plan, 4));
        word(&mut sheets, text.len() as u32);
        sheets.extend(text);
        for (width, desktop, font) in [
            (411, false, 22),
            (620, false, 22),
            (1024, true, 18),
            (1363, true, 12),
        ] {
            let packet =
                render_remote_with_css(html, false, width, 587, &Measure, &sheets).unwrap();
            assert_eq!((read(&packet, 32) >> 2) & 3, 1);
            let mut at = HEADER_BYTES;
            let mut rendered = String::new();
            let mut heading = false;
            for _ in 0..read(&packet, 24) {
                let len = read(&packet, at + 32) as usize;
                if read(&packet, at) == 2 {
                    let text = std::str::from_utf8(&packet[at + 36..at + 36 + len]).unwrap();
                    rendered.push_str(text);
                    if text.contains("Responsive") || text.contains("heading") {
                        assert_eq!(read(&packet, at + 24), font);
                        heading = true;
                    }
                }
                at += 36 + len;
            }
            assert_eq!(rendered.contains("Desktop"), desktop);
            assert_eq!(rendered.contains("Mobile"), !desktop);
            assert!(heading);
        }
    }
    #[test]
    fn closed_mobile_disclosure_does_not_export_hidden_paint_or_link_targets() {
        for (attr, visible) in [("", false), ("open", true), ("open='false'", true)] {
            let html = format!(
                "<style>.menu{{display:none}}@media (width<=900px){{.menu{{display:block}}}}</style><details class=menu {attr}><summary>Menu label</summary><a href='/guide'>Guide route</a></details><p>After</p>"
            );
            let packet = render_remote(html.as_bytes(), false, 411, 587, &Measure).unwrap();
            let text = parse(&packet)
                .into_iter()
                .map(|(_, _, s)| s)
                .collect::<Vec<_>>()
                .join(" ");
            assert!(text.contains("Menu label") && text.contains("After"));
            assert_eq!(text.contains("Guide route"), visible);
            assert_eq!(read(&packet, 28), u32::from(visible));
        }
    }
    #[test]
    fn responsive_width_and_limits() {
        let a = render(Page::Guide, 320, 500, &Measure).unwrap();
        let b = render(Page::Guide, 768, 500, &Measure).unwrap();
        assert_eq!(read(&a, 12), 320);
        assert_eq!(read(&b, 12), 768);
        assert!(read(&a, 20) >= read(&b, 20));
        assert!(render(Page::Home, 0, 500, &Measure).is_err());
        assert!(render(Page::Home, 1601, 500, &Measure).is_err());
        assert!(render(Page::Home, 320, 1601, &Measure).is_err());
    }
    unsafe extern "C" fn host_measure(
        _: *mut c_void,
        text: *const u8,
        len: usize,
        font: u32,
    ) -> i32 {
        // SAFETY: bridge supplies valid Rust string for the synchronous callback.
        let bytes = unsafe { std::slice::from_raw_parts(text, len) };
        let Ok(value) = std::str::from_utf8(bytes) else {
            return -1;
        };
        (value.chars().count() as u32 * font / 2) as i32
    }
    unsafe extern "C" fn failed_measure(_: *mut c_void, _: *const u8, _: usize, _: u32) -> i32 {
        -1
    }
    #[test]
    fn actual_ffi_callback_packet_and_atomic_capacity_failure() {
        let mut buffer = vec![0xA5; MAX_PACKET];
        let count = unsafe {
            sb_android_render(
                1,
                360,
                600,
                Some(host_measure),
                std::ptr::null_mut(),
                buffer.as_mut_ptr(),
                buffer.len(),
            )
        };
        assert_eq!(
            &buffer[..count],
            &render(Page::Home, 360, 600, &Measure).unwrap()
        );
        assert!(
            parse(&buffer[..count])
                .iter()
                .any(|(kind, _, _)| *kind == 2)
        );
        let mut small = [0xA5; 32];
        for callback in [
            host_measure as super::Measure,
            failed_measure as super::Measure,
        ] {
            let count = unsafe {
                sb_android_render(
                    1,
                    360,
                    600,
                    Some(callback),
                    std::ptr::null_mut(),
                    small.as_mut_ptr(),
                    small.len(),
                )
            };
            assert_eq!(count, 0);
            assert_eq!(small, [0xA5; 32]);
        }
        let before = buffer.clone();
        let count = unsafe {
            sb_android_render(
                1,
                360,
                600,
                Some(failed_measure),
                std::ptr::null_mut(),
                buffer.as_mut_ptr(),
                buffer.len(),
            )
        };
        assert_eq!(count, 0);
        assert_eq!(buffer, before);
    }
    #[test]
    fn no_arbitrary_urls_and_failed_ffi_does_not_write() {
        assert!(Page::address("https://example.com").is_none());
        assert!(Page::address("file:///a").is_none());
        let mut b = [9u8; 32];
        unsafe {
            assert_eq!(
                sb_android_render(
                    99,
                    360,
                    600,
                    None,
                    std::ptr::null_mut(),
                    b.as_mut_ptr(),
                    b.len()
                ),
                0
            );
        }
        assert_eq!(b, [9u8; 32]);
    }

    fn links(packet: &[u8]) -> Vec<String> {
        let mut at = HEADER_BYTES;
        for _ in 0..read(packet, 24) {
            at += 36 + read(packet, at + 32) as usize;
        }
        let mut result = Vec::new();
        for _ in 0..read(packet, 28) {
            let n = read(packet, at) as usize;
            at += 4;
            result.push(std::str::from_utf8(&packet[at..at + n]).unwrap().into());
            at += n;
        }
        assert_rounded_tail(packet, at);
        result
    }
    #[test]
    fn remote_html_real_text_and_relative_links_inert_active_content() {
        let page=br#"<!doctype html><html><head><style>body{color:#123456}</style><script>window.alert('never paint this')</script></head><body><h1>Example Domain</h1><p>Real static HTML text.</p><a href='../next?q=2'>Next page</a><a href='https://iana.org/domains/example'>Public page</a><a href='javascript:alert(1)'>No script</a><a href='local:home'>No local route</a><a href='https://example.com' onclick='alert(1)'>No handler</a></body></html>"#;
        let packet = render_remote(page, false, 360, 600, &Measure).unwrap();
        assert_eq!(read(&packet, 8), REMOTE);
        let commands = parse(&packet);
        let content = commands
            .iter()
            .filter(|(k, _, _)| *k == 2)
            .map(|(_, _, s)| s.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(content.contains("Example Domain") && content.contains("Real static HTML text"));
        assert!(!content.contains("never paint this"));
        let links = links(&packet);
        assert_eq!(links, ["../next?q=2", "https://iana.org/domains/example"]);
        assert!(
            commands
                .iter()
                .any(|(k, id, s)| *k == 2 && *id == 1 && s.contains("Next"))
        );
        assert!(
            commands
                .iter()
                .any(|(k, id, s)| *k == 2 && *id == 0 && s.contains("No script"))
        );
    }
    #[test]
    fn remote_plain_escapes_markup_and_ffi_refuses_overflow() {
        let text = b"A literal <script> and <a href='https://example.com'> text";
        let packet = render_remote(text, true, 360, 600, &Measure).unwrap();
        let content = parse(&packet)
            .iter()
            .map(|(_, _, s)| s.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(content.contains("<script>"));
        assert!(links(&packet).is_empty());
        assert!(render_remote(&[0xff], false, 360, 600, &Measure).is_err());
        assert!(render_remote(&vec![b'x'; MAX_DOCUMENT + 1], true, 360, 600, &Measure).is_err());
        let mut out = [0xA5; 64];
        let n = unsafe {
            sb_android_render_remote(
                text.as_ptr(),
                text.len(),
                1,
                360,
                600,
                Some(host_measure),
                std::ptr::null_mut(),
                out.as_mut_ptr(),
                out.len(),
            )
        };
        assert_eq!(n, 0);
        assert_eq!(out, [0xA5; 64]);
    }

    #[test]
    fn remote_base_disables_relative_links_and_css_limit_falls_back() {
        let packet=render_remote(br#"<html><head><base href='https://other.example.org/path/'></head><body><h1>Page with base</h1><a href='relative'>Relative</a><a href='https://example.com/absolute'>Absolute</a></body></html>"#,false,360,600,&Measure).unwrap();
        assert_eq!(read(&packet, 32) & 2, 2);
        assert_eq!(links(&packet), ["https://example.com/absolute"]);
        let mut html = String::from("<html><head>");
        for _ in 0..6 {
            html.push_str("<style>");
            html.push_str(&"p{color:red}".repeat(2500));
            html.push_str("</style>");
        }
        html.push_str("</head><body><p>Readable fallback</p></body></html>");
        let packet = render_remote(html.as_bytes(), false, 360, 600, &Measure).unwrap();
        assert_eq!(read(&packet, 32) & 1, 1);
        assert!(
            parse(&packet)
                .iter()
                .any(|(k, _, s)| *k == 2 && s.contains("Readable"))
        );
        let deep = "<div>".repeat(200) + "too deep" + &"</div>".repeat(200);
        assert!(render_remote(deep.as_bytes(), false, 360, 600, &Measure).is_err());
    }
}
