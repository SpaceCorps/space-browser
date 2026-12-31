//! Native shell model backed by the actual Space Browser document/layout.
//! Static developer preview: trusted local fixtures and explicitly typed public HTTP(S).
pub mod chrome;
pub mod paint;
pub mod static_page;
pub use chrome::{BrowserShell, ChromeTarget, CursorHint, MAX_TABS};
use space_browser::{
    css,
    html::{self, Document, NodeId, NodeKind, ScanMode},
    layout::{self, DisplayList, DrawKind, Rect, Scroll, Viewport},
};
use static_page::{RemoteSnapshot, Source};
pub const TAB_STRIP_HEIGHT: u32 = 24;
pub const CHROME_HEIGHT: u32 = 56;
pub const STATUS_HEIGHT: u32 = 18;
pub const ZOOM_STEPS: [u16; 8] = [80, 90, 100, 110, 125, 150, 175, 200];
pub const MAX_SURFACE_PIXELS: u64 = 8_388_608;
pub const MAX_DIMENSION: u32 = 4096;
const MAX_HISTORY: usize = 32;
const MAX_ADDRESS: usize = space_browser_network::MAX_URL_BYTES;
const MAX_HISTORY_BYTES: usize = 2 * 1024 * 1024;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageId {
    Home,
    Layout,
    Guide,
}
impl PageId {
    pub fn address(self) -> &'static str {
        match self {
            Self::Home => "local:home",
            Self::Layout => "local:layout",
            Self::Guide => "local:guide",
        }
    }
    pub fn html(self) -> &'static [u8] {
        match self {
            Self::Home => include_bytes!("../fixtures/home.html"),
            Self::Layout => include_bytes!("../fixtures/layout.html"),
            Self::Guide => include_bytes!("../fixtures/guide.html"),
        }
    }
    pub fn from_address(s: &str) -> Option<Self> {
        match s.trim() {
            "local:home" => Some(Self::Home),
            "local:layout" => Some(Self::Layout),
            "local:guide" => Some(Self::Guide),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SurfaceSize {
    pub width: u32,
    pub height: u32,
}
impl SurfaceSize {
    pub fn valid(self) -> bool {
        self.width >= 400
            && self.height >= 200
            && self.width <= MAX_DIMENSION
            && self.height <= MAX_DIMENSION
            && u64::from(self.width) * u64::from(self.height) <= MAX_SURFACE_PIXELS
    }
    pub fn bounded(self) -> Self {
        let mut w = self.width.clamp(400, MAX_DIMENSION);
        let mut h = self.height.clamp(200, MAX_DIMENSION);
        if u64::from(w) * u64::from(h) > MAX_SURFACE_PIXELS {
            let k = (MAX_SURFACE_PIXELS as f64 / (f64::from(w) * f64::from(h))).sqrt();
            w = (f64::from(w) * k).floor() as u32;
            h = (f64::from(h) * k).floor() as u32;
        }
        Self {
            width: w,
            height: h,
        }
    }
}
/// Fixed-point device scale; all paint and hit tests use the same transform.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dpi(u32);
impl Dpi {
    pub fn from_scale(s: f64) -> Self {
        Self(if s.is_finite() {
            (s.clamp(1.0, 2.5) * 1024.).round() as u32
        } else {
            1024
        })
    }
    pub fn scale(self) -> f32 {
        self.0 as f32 / 1024.
    }
    /// Chrome uses device DPI; only page content multiplies by browser zoom.
    pub fn with_zoom(self, percent: u16) -> Self {
        Self(((self.0 * u32::from(percent) + 50) / 100).clamp(512, 5120))
    }
    pub fn px(self, n: i32) -> i32 {
        (i64::from(n) * i64::from(self.0)).div_euclid(1024) as i32
    }
    pub fn css(self, n: i32) -> i32 {
        (i64::from(n) * 1024).div_euclid(i64::from(self.0)) as i32
    }
    /// Inverse of floor-scaled paint rectangles for a device pixel cell,
    /// not the dimension conversion. At 1.5x, CSS x=1 paints pixels 1..3;
    /// physical pixel 1 must hit CSS x=1, not the preceding CSS pixel.
    pub fn hit_css(self, n: i32) -> i32 {
        ((i64::from(n) + 1) * 1024 - 1).div_euclid(i64::from(self.0)) as i32
    }

    pub fn rect(self, r: Rect) -> Rect {
        let x = self.px(r.x);
        let y = self.px(r.y);
        let x1 = self.px(r.x + r.width as i32);
        let y1 = self.px(r.y + r.height as i32);
        Rect {
            x,
            y,
            width: (x1 - x).max(0) as u32,
            height: (y1 - y).max(0) as u32,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Geometry {
    pub size: SurfaceSize,
    pub dpi: Dpi,
    pub content_dpi: Dpi,
    pub zoom_percent: u16,
    pub content_top: i32,
    pub content_bottom: i32,
    pub viewport: Viewport,
}
impl Geometry {
    pub fn new(size: SurfaceSize, dpi: Dpi) -> Result<Self, Error> {
        Self::with_zoom(size, dpi, 100)
    }
    pub fn with_zoom(size: SurfaceSize, dpi: Dpi, zoom_percent: u16) -> Result<Self, Error> {
        if !size.valid() || !ZOOM_STEPS.contains(&zoom_percent) {
            return Err(Error::SurfaceLimit);
        }
        let content_top = dpi.px(CHROME_HEIGHT as i32);
        let content_bottom = size.height as i32 - dpi.px(STATUS_HEIGHT as i32);
        let content_dpi = dpi.with_zoom(zoom_percent);
        let width = content_dpi.css(size.width as i32);
        let height = content_dpi.css(content_bottom - content_top);
        if dpi.css(size.width as i32) < 320 || width < 80 || height < 64 {
            return Err(Error::SurfaceLimit);
        }
        Ok(Self {
            size,
            dpi,
            content_dpi,
            zoom_percent,
            content_top,
            content_bottom,
            viewport: Viewport {
                width: width as u32,
                height: height as u32,
            },
        })
    }
    pub fn chrome_width(self) -> i32 {
        self.dpi.css(self.size.width as i32)
    }
    pub fn content_rect(self) -> Rect {
        Rect {
            x: 0,
            y: self.content_top,
            width: self.size.width,
            height: (self.content_bottom - self.content_top) as u32,
        }
    }
    pub fn content_point(self, x: i32, y: i32) -> Option<(i32, i32)> {
        if x < 0 || x >= self.size.width as i32 || y < self.content_top || y >= self.content_bottom
        {
            return None;
        }
        let x = self.content_dpi.hit_css(x);
        let y = self.content_dpi.hit_css(y - self.content_top);
        (x >= 0 && y >= 0 && x < self.viewport.width as i32 && y < self.viewport.height as i32)
            .then_some((x, y))
    }
    pub fn content_pixels(self, r: Rect) -> Rect {
        let mut r = self.content_dpi.rect(r);
        r.y += self.content_top;
        r
    }
}
pub fn contains(r: Rect, x: i32, y: i32) -> bool {
    x >= r.x && y >= r.y && x < r.x + r.width as i32 && y < r.y + r.height as i32
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    SurfaceLimit,
    UnknownAddress,
    StaticPage(static_page::Error),
    Html,
    Css,
    Layout,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}
struct Page {
    document: Document,
    style: css::StyleTable,
    display: DisplayList,
    title: String,
}
impl Page {
    fn load(source: &Source, view: Viewport) -> Result<Self, Error> {
        let document = html::parse(source.html(), source.html_limits(), ScanMode::Auto)
            .map_err(|_| Error::Html)?;
        let style = css::compute(&document, &[], source.css_limits()).map_err(|_| Error::Css)?;
        let display = layout::layout(&document, &style, view, source.layout_limits())
            .map_err(|_| Error::Layout)?;
        let title = document
            .first_element("title")
            .and_then(|id| document.text_content(id))
            .unwrap_or_else(|| source.address().to_owned());
        let title: String = title
            .chars()
            .filter(|c| !c.is_control())
            .take(160)
            .collect();
        Ok(Self {
            document,
            style,
            display,
            title,
        })
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
struct HistoryEntry {
    page: Source,
    scroll: Scroll,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AddressEdit {
    pub draft: String,
    pub focused: bool,
    pub selected_all: bool,
    pub cursor: usize,
}
impl AddressEdit {
    fn new(address: &str) -> Self {
        let draft = address.to_owned();
        Self {
            cursor: draft.len(),
            draft,
            focused: false,
            selected_all: false,
        }
    }
    pub fn focus(&mut self, select: bool) {
        self.focused = true;
        self.selected_all = select;
        self.cursor = self.draft.len();
    }
    pub fn insert(&mut self, s: &str) {
        if !self.focused {
            return;
        }
        let text: String = s
            .chars()
            .filter(|c| c.is_ascii() && !c.is_ascii_control())
            .collect();
        if text.is_empty() {
            return;
        }
        if self.selected_all {
            self.draft.clear();
            self.cursor = 0;
            self.selected_all = false
        }
        let rest = MAX_ADDRESS.saturating_sub(self.draft.len());
        let n = text.len().min(rest);
        self.draft.insert_str(self.cursor, &text[..n]);
        self.cursor += n;
    }
    pub fn backspace(&mut self) {
        if self.selected_all {
            self.draft.clear();
            self.cursor = 0;
            self.selected_all = false
        } else if self.cursor > 0 {
            self.cursor -= 1;
            self.draft.remove(self.cursor);
        }
    }
    pub fn delete(&mut self) {
        if self.selected_all {
            self.draft.clear();
            self.cursor = 0;
            self.selected_all = false
        } else if self.cursor < self.draft.len() {
            self.draft.remove(self.cursor);
        }
    }
    pub fn left(&mut self) {
        if self.selected_all {
            self.selected_all = false;
            self.cursor = 0
        } else {
            self.cursor = self.cursor.saturating_sub(1)
        }
    }
    pub fn right(&mut self) {
        if self.selected_all {
            self.selected_all = false;
            self.cursor = self.draft.len()
        } else {
            self.cursor = (self.cursor + 1).min(self.draft.len())
        }
    }
    pub fn home(&mut self) {
        self.selected_all = false;
        self.cursor = 0;
    }
    pub fn end(&mut self) {
        self.selected_all = false;
        self.cursor = self.draft.len();
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PaintHit {
    pub node: NodeId,
    pub rect: Rect,
    pub kind: DrawKind,
}
pub struct Shell {
    geometry: Geometry,
    source: Source,
    page: Page,
    history: Vec<HistoryEntry>,
    history_index: usize,
    scroll: Scroll,
    pub address: AddressEdit,
    pub status: String,
    pub selected_hit: Option<PaintHit>,
}
impl Shell {
    pub fn new(size: SurfaceSize, dpi: Dpi) -> Result<Self, Error> {
        let geometry = Geometry::new(size, dpi)?;
        let source = Source::Local(PageId::Home);
        let page = Page::load(&source, geometry.viewport)?;
        Ok(Self {
            geometry,
            source: source.clone(),
            page,
            history: vec![HistoryEntry {
                page: source.clone(),
                scroll: Scroll::default(),
            }],
            history_index: 0,
            scroll: Scroll::default(),
            address: AddressEdit::new(source.address()),
            status: "Developer preview / local document / no scripts".into(),
            selected_hit: None,
        })
    }
    pub fn geometry(&self) -> Geometry {
        self.geometry
    }
    pub fn page_id(&self) -> Option<PageId> {
        self.source.local()
    }
    pub fn committed_address(&self) -> &str {
        self.source.address()
    }
    pub fn is_remote(&self) -> bool {
        self.source.local().is_none()
    }
    pub fn chrome_badge(&self) -> &'static str {
        if self.is_remote() {
            "Static web"
        } else {
            "Local preview"
        }
    }
    pub fn commit_static(&mut self, snapshot: RemoteSnapshot) -> Result<(), Error> {
        self.navigate_source(Source::Remote(std::sync::Arc::new(snapshot)))
    }
    pub fn history_bytes(&self) -> usize {
        self.history.iter().map(|h| h.page.bytes()).sum()
    }
    fn loaded_status(&self) -> String {
        self.source.status()
    }
    pub fn title(&self) -> &str {
        &self.page.title
    }
    pub fn document(&self) -> &Document {
        &self.page.document
    }
    pub fn display(&self) -> &DisplayList {
        &self.page.display
    }
    pub fn scroll(&self) -> Scroll {
        self.scroll
    }
    pub fn can_back(&self) -> bool {
        self.history_index > 0
    }
    pub fn can_forward(&self) -> bool {
        self.history_index + 1 < self.history.len()
    }
    pub fn history_len(&self) -> usize {
        self.history.len()
    }
    pub fn resize(&mut self, size: SurfaceSize, dpi: Dpi) -> Result<(), Error> {
        self.commit_geometry(Geometry::with_zoom(size, dpi, self.geometry.zoom_percent)?)
    }
    fn commit_geometry(&mut self, geometry: Geometry) -> Result<(), Error> {
        if geometry.viewport != self.geometry.viewport {
            let display = layout::layout(
                &self.page.document,
                &self.page.style,
                geometry.viewport,
                self.source.layout_limits(),
            )
            .map_err(|_| Error::Layout)?;
            self.page.display = display;
            self.scroll = self.page.display.clamp_scroll(self.scroll);
            self.history[self.history_index].scroll = self.scroll;
            self.selected_hit = None;
        }
        self.geometry = geometry;
        Ok(())
    }
    pub fn set_zoom(&mut self, percent: u16) -> Result<(), Error> {
        self.commit_geometry(Geometry::with_zoom(
            self.geometry.size,
            self.geometry.dpi,
            percent,
        )?)?;
        self.status = format!("Page zoom {percent}%");
        Ok(())
    }
    pub fn zoom_step(&mut self, up: bool) -> Result<(), Error> {
        let i = ZOOM_STEPS
            .iter()
            .position(|&z| z == self.geometry.zoom_percent)
            .unwrap_or(2);
        let next = if up {
            (i + 1).min(ZOOM_STEPS.len() - 1)
        } else {
            i.saturating_sub(1)
        };
        self.set_zoom(ZOOM_STEPS[next])
    }
    pub fn navigate(&mut self, id: PageId) -> Result<(), Error> {
        self.navigate_source(Source::Local(id))
    }
    fn navigate_source(&mut self, source: Source) -> Result<(), Error> {
        let page = Page::load(&source, self.geometry.viewport)?;
        self.history[self.history_index].scroll = self.scroll;
        self.history.truncate(self.history_index + 1);
        if source.address() == self.source.address() {
            self.history[self.history_index].page = source.clone();
        } else {
            self.history.push(HistoryEntry {
                page: source.clone(),
                scroll: Scroll::default(),
            });
        }
        while self.history.len() > 1
            && (self.history.len() > MAX_HISTORY || self.history_bytes() > MAX_HISTORY_BYTES)
        {
            self.history.remove(0);
        }
        self.history_index = self.history.len() - 1;
        self.page = page;
        self.source = source;
        self.scroll = Scroll::default();
        self.history[self.history_index].scroll = self.scroll;
        self.address = AddressEdit::new(self.source.address());
        self.selected_hit = None;
        self.status = self.loaded_status();
        Ok(())
    }
    pub fn submit_address(&mut self) -> Result<(), Error> {
        let Some(id) = PageId::from_address(&self.address.draft) else {
            self.status =
                "Blocked address: use approved local fixtures or explicitly typed HTTP(S) in the native window"
                    .into();
            return Err(Error::UnknownAddress);
        };
        self.navigate(id)
    }
    pub fn escape_address(&mut self) {
        self.address = AddressEdit::new(self.source.address())
    }
    pub fn reload(&mut self) -> Result<(), Error> {
        let page = Page::load(&self.source, self.geometry.viewport)?;
        self.page = page;
        self.scroll = self.page.display.clamp_scroll(self.scroll);
        self.history[self.history_index].scroll = self.scroll;
        self.selected_hit = None;
        self.status = if self.is_remote() {
            "Cached static snapshot reloaded / type URL + Enter to fetch again".into()
        } else {
            "Local document reloaded".into()
        };
        Ok(())
    }
    fn restore(&mut self, index: usize) -> Result<(), Error> {
        let entry = self.history[index].clone();
        let page = Page::load(&entry.page, self.geometry.viewport)?;
        self.history[self.history_index].scroll = self.scroll;
        self.page = page;
        self.source = entry.page;
        self.history_index = index;
        self.scroll = self.page.display.clamp_scroll(entry.scroll);
        self.history[self.history_index].scroll = self.scroll;
        self.address = AddressEdit::new(self.source.address());
        self.selected_hit = None;
        self.status = self.loaded_status();
        Ok(())
    }
    pub fn back(&mut self) -> Result<bool, Error> {
        if !self.can_back() {
            return Ok(false);
        }
        self.restore(self.history_index - 1)?;
        Ok(true)
    }
    pub fn forward(&mut self) -> Result<bool, Error> {
        if !self.can_forward() {
            return Ok(false);
        }
        self.restore(self.history_index + 1)?;
        Ok(true)
    }
    pub fn scroll_by(&mut self, dx: i32, dy: i32) {
        let x = (i64::from(self.scroll.x) + i64::from(dx)).clamp(0, i64::from(u32::MAX)) as u32;
        let y = (i64::from(self.scroll.y) + i64::from(dy)).clamp(0, i64::from(u32::MAX)) as u32;
        let s = self.page.display.clamp_scroll(Scroll { x, y });
        if s != self.scroll {
            self.scroll = s;
            self.history[self.history_index].scroll = s;
            self.selected_hit = None;
        }
    }
    pub fn hit_content(&self, x: i32, y: i32) -> Option<PaintHit> {
        let (x, y) = self.geometry.content_point(x, y)?;
        let v = self.page.display.hit_test(self.scroll, x, y)?;
        Some(PaintHit {
            node: v.command.node,
            rect: v.viewport_rect,
            kind: v.command.kind,
        })
    }
    /// Content action only; BrowserShell handles native tab/toolbar controls.
    pub fn click(&mut self, x: i32, y: i32) -> Result<(), Error> {
        self.address.focused = false;
        self.address.selected_all = false;
        // The actual *current* document and display list are committed
        // together. No stale external node ID, URL fetch or DOM click event.
        if !self.is_remote()
            && let Some((vx, vy)) = self.geometry.content_point(x, y)
            && let Some(anchor) = layout::local_anchor_at(
                &self.page.document,
                &self.page.display,
                self.scroll,
                vx,
                vy,
            )
        {
            let target = match anchor.page_id {
                "home" => Some(PageId::Home),
                "layout" => Some(PageId::Layout),
                "guide" => Some(PageId::Guide),
                _ => None,
            };
            if let Some(target) = target {
                return self.navigate(target);
            }
            self.selected_hit = self.hit_content(x, y);
            self.status = "Blocked link: target is not an approved local page".into();
            return Ok(());
        }
        self.selected_hit = self.hit_content(x, y);
        if let Some(hit) = self.selected_hit {
            let mut n = self.page.document.node(hit.node);
            if n.is_some_and(|n| matches!(n.kind, NodeKind::Text(_))) {
                n = n
                    .and_then(|n| n.parent)
                    .and_then(|p| self.page.document.node(p));
            }
            let tag = n
                .and_then(|n| {
                    if let NodeKind::Element { name, .. } = &n.kind {
                        Some(name.as_str())
                    } else {
                        None
                    }
                })
                .unwrap_or("node");
            let kind = match hit.kind {
                DrawKind::Fill(_) => "fill",
                DrawKind::Text { .. } => "text",
                DrawKind::ImagePlaceholder { .. } => "placeholder",
            };
            self.status = format!(
                "Paint hit #{} <{}> / {} / viewport geometry",
                hit.node.index(),
                tag,
                kind
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::{Canvas, Painter};
    use space_browser::layout::Color;
    const DIM: SurfaceSize = SurfaceSize {
        width: 1180,
        height: 760,
    };
    fn shell() -> Shell {
        Shell::new(DIM, Dpi::from_scale(1.)).unwrap()
    }
    #[test]
    fn strict_local_allowlist_and_editing_never_treat_external_as_file_or_url() {
        let mut s = shell();
        s.address.focus(true);
        s.address.insert("https://example.test/");
        assert_eq!(s.submit_address(), Err(Error::UnknownAddress));
        assert_eq!(s.page_id(), Some(PageId::Home));
        assert_eq!(s.history_len(), 1);
        for x in [
            "C:/Users/data",
            "file:///tmp/x",
            "local:../guide",
            "local:guide?x",
            "local:guide#x",
            "http://127.0.0.1",
            "javascript:alert(1)",
            "local:secret",
        ] {
            assert!(PageId::from_address(x).is_none())
        }
        s.address.focus(true);
        s.address.insert("local:guidx");
        s.address.backspace();
        s.address.insert("e");
        assert_eq!(s.address.draft, "local:guide");
        s.submit_address().unwrap();
        assert_eq!(s.page_id(), Some(PageId::Guide));
        s.address.focus(true);
        s.address.insert(&"a".repeat(MAX_ADDRESS + 1));
        assert_eq!(s.address.draft.len(), MAX_ADDRESS);
        s.escape_address();
        assert_eq!(s.address.draft, "local:guide");
    }
    #[test]
    fn actual_history_scroll_restore_truncation_and_reload() {
        let mut s = shell();
        s.navigate(PageId::Guide).unwrap();
        assert!(s.display().page_size().height > s.geometry().viewport.height);
        s.scroll_by(0, 350);
        let y = s.scroll().y;
        assert!(y > 0);
        assert!(s.back().unwrap());
        assert_eq!(s.page_id(), Some(PageId::Home));
        assert!(s.forward().unwrap());
        assert_eq!(s.page_id(), Some(PageId::Guide));
        assert_eq!(s.scroll().y, y);
        s.reload().unwrap();
        assert_eq!(s.scroll().y, y);
        s.back().unwrap();
        s.navigate(PageId::Layout).unwrap();
        assert!(!s.can_forward());
        assert_eq!(s.history_len(), 2);
        for i in 0..50 {
            s.navigate(if i % 2 == 0 {
                PageId::Guide
            } else {
                PageId::Layout
            })
            .unwrap();
        }
        assert!(s.history_len() <= MAX_HISTORY);
        s.scroll_by(i32::MAX, i32::MAX);
        assert_eq!(
            s.scroll(),
            s.display().clamp_scroll(Scroll {
                x: u32::MAX,
                y: u32::MAX
            })
        );
        s.scroll_by(i32::MIN, i32::MIN);
        assert_eq!(s.scroll(), Scroll::default());
    }
    #[test]
    fn actual_display_geometry_hit_test_at_scaled_dpi_and_scroll() {
        let mut s = shell();
        s.navigate(PageId::Guide).unwrap();
        s.resize(
            SurfaceSize {
                width: 1400,
                height: 900,
            },
            Dpi::from_scale(1.5),
        )
        .unwrap();
        s.scroll_by(0, 150);
        let geom = s.geometry();
        assert!(s.hit_content(10, geom.content_top - 1).is_none());
        assert!(s.hit_content(10, geom.content_bottom).is_none());
        let hit = s
            .display()
            .visible(s.scroll())
            .find(|v| {
                matches!(v.command.kind, DrawKind::Text { .. })
                    && v.clip.width > 4
                    && v.clip.height > 4
            })
            .unwrap();
        let x = hit.clip.x + 2;
        let y = hit.clip.y + 2;
        let p = geom.content_pixels(Rect {
            x,
            y,
            width: 1,
            height: 1,
        });
        let px = p.x + if p.width > 1 { 1 } else { 0 };
        let py = p.y + if p.height > 1 { 1 } else { 0 };
        let (cx, cy) = geom.content_point(px, py).unwrap();
        let expect = s.display().hit_test(s.scroll(), cx, cy).unwrap();
        let got = s.hit_content(px, py).unwrap();
        assert_eq!(got.node, expect.command.node);
        assert_eq!(got.kind, expect.command.kind);
        s.click(px, py).unwrap();
        assert_eq!(s.selected_hit, Some(got));
        assert!(s.status.contains("Paint hit"));
    }
    #[test]
    fn native_chrome_clicks_use_actual_history_navigation() {
        let mut s = BrowserShell::new(DIM, Dpi::from_scale(1.)).unwrap();
        s.navigate(PageId::Guide).unwrap();
        let c = s.chrome();
        s.click(c.back.x + 2, c.back.y + 2).unwrap();
        assert_eq!(s.page_id(), Some(PageId::Home));
        s.click(c.forward.x + 2, c.forward.y + 2).unwrap();
        assert_eq!(s.page_id(), Some(PageId::Guide));
        s.click(c.address.x + 2, c.address.y + 2).unwrap();
        assert!(s.address.focused && s.address.selected_all);
    }
    #[test]
    fn real_cpu_pixels_and_hidden_nodes_and_scroll_change_surface() {
        let mut s = BrowserShell::new(DIM, Dpi::from_scale(1.)).unwrap();
        let painter =
            Painter::system().expect("installed system font available for native raster preview");
        let mut canvas = Canvas::new(DIM).unwrap();
        let stats = painter.paint(&s, &mut canvas).unwrap();
        assert!(stats.commands > 15 && stats.glyphs > 80);
        assert_eq!(
            canvas.pixels().len(),
            DIM.width as usize * DIM.height as usize
        );
        assert!(
            canvas.pixels().contains(&0xf4f7fb),
            "actual home CSS body fill"
        );
        let first = canvas.digest();
        s.navigate(PageId::Layout).unwrap();
        assert!(
            s.display()
                .commands()
                .iter()
                .filter_map(|c| if let DrawKind::Text { content, .. } = c.kind {
                    s.display().text(content)
                } else {
                    None
                })
                .all(|text| !text.contains("HIDDEN TEST STRING"))
        );
        painter.paint(&s, &mut canvas).unwrap();
        assert_ne!(canvas.digest(), first);
        s.navigate(PageId::Guide).unwrap();
        let before = painter.paint(&s, &mut canvas).unwrap();
        let digest = canvas.digest();
        s.scroll_by(0, 330);
        let after = painter.paint(&s, &mut canvas).unwrap();
        assert_ne!(canvas.digest(), digest);
        assert!(before.commands > 0 && after.commands > 0);
    }
    #[test]
    fn bounded_surface_clipping_alpha_and_huge_line_does_not_escape() {
        assert!(
            Canvas::new(SurfaceSize {
                width: 100_000,
                height: 100_000
            })
            .is_err()
        );
        let dim = SurfaceSize {
            width: 500,
            height: 300,
        };
        let mut c = Canvas::new(dim).unwrap();
        c.clear(Color::WHITE);
        let clip = Rect {
            x: 5,
            y: 5,
            width: 10,
            height: 10,
        };
        c.fill(
            Rect {
                x: -100,
                y: -100,
                width: 500,
                height: 500,
            },
            Color(255, 0, 0, 128),
            clip,
        );
        assert_eq!(c.pixel(0, 0), Some(0xffffff));
        assert_eq!(c.pixel(6, 6), Some(0xff7f7f));
        c.line(
            (-1_000_000, -1_000_000),
            (1_000_000, 1_000_000),
            Color::BLACK,
            clip,
        );
        assert_eq!(c.pixel(9, 9), Some(0));
        assert_eq!(c.pixel(15, 15), Some(0xffffff));
        c.rounded(
            Rect {
                x: 2,
                y: 2,
                width: 2,
                height: 2,
            },
            10,
            Color::BLACK,
            c.rect(),
        );
        assert_eq!(c.pixels().len(), (dim.width * dim.height) as usize);
    }
}

#[cfg(test)]
mod native_anchor_tests {
    use super::*;
    #[test]
    fn explicit_actual_painted_local_link_navigates_without_generic_click_dispatch() {
        let mut s = Shell::new(
            SurfaceSize {
                width: 1180,
                height: 760,
            },
            Dpi::from_scale(1.),
        )
        .unwrap();
        let mut pos = None;
        for v in s.display().visible(s.scroll()) {
            let x = v.clip.x + v.clip.width as i32 / 2;
            let y = v.clip.y + v.clip.height as i32 / 2;
            if layout::local_anchor_at(s.document(), s.display(), s.scroll(), x, y)
                .is_some_and(|a| a.page_id == "layout")
            {
                let p = s.geometry().content_pixels(Rect {
                    x,
                    y,
                    width: 1,
                    height: 1,
                });
                pos = Some((p.x, p.y));
                break;
            }
        }
        let (x, y) = pos.expect("real painted local anchor");
        s.click(x, y).unwrap();
        assert_eq!(s.page_id(), Some(PageId::Layout));
        assert_eq!(s.history_len(), 2);
        assert!(s.back().unwrap());
        assert_eq!(s.page_id(), Some(PageId::Home));
    }
}

#[cfg(test)]
mod dpi_edge_tests {
    use super::*;
    #[test]
    fn exact_inverse_for_every_painted_pixel_at_fractional_dpi() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5] {
            let d = Dpi::from_scale(scale);
            for css in 0..400 {
                for pixel in d.px(css)..d.px(css + 1) {
                    assert_eq!(d.hit_css(pixel), css, "scale={scale}, physical={pixel}");
                }
            }
        }
    }
}
