//! Native shell model backed by the actual Space Browser document/layout.
//! Static developer preview: trusted local fixtures and explicitly typed public HTTP(S).
pub mod chrome;
pub mod paint;
pub mod remote_links;
pub mod static_assets;
pub mod static_page;
pub use chrome::{BrowserShell, ChromeTarget, CursorHint, MAX_TABS};
use remote_links::{LinkError, RemoteLink};
use space_browser::{
    css,
    html::{self, Document, NodeId, NodeKind, ScanMode},
    layout::{self, DisplayList, DrawKind, Rect, Scroll, Viewport},
};
use space_browser_network::LinkTarget;
use space_browser_text_shaping::raster_face::RasterFace;
use static_page::{RemoteSnapshot, Source};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};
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
fn page_layout(
    doc: &Document,
    style: &css::StyleTable,
    view: Viewport,
    limits: layout::Limits,
    font: Option<&RasterFace>,
) -> Result<DisplayList, Error> {
    match font {
        Some(face) => layout::layout_with_measurer(doc, style, view, limits, face),
        None => layout::layout(doc, style, view, limits),
    }
    .map_err(|_| Error::Layout)
}
struct Page {
    document: Document,
    style: css::StyleTable,
    display: DisplayList,
    title: String,
    images: BTreeMap<NodeId, Arc<space_browser_raster::Image>>,
    css_applied: usize,
}
impl Page {
    /// Compute from the committed document and its already adopted immutable
    /// linked sheets. Resizing/zooming never plans, fetches or decodes assets.
    fn responsive_style(
        source: &Source,
        document: &Document,
        view: Viewport,
        cache: &RefCell<css::AuthorSheetCache>,
    ) -> Result<(css::StyleTable, usize), Error> {
        let linked = source
            .assets()
            .map(|a| a.linked(document))
            .unwrap_or_default();
        let scope = source.cache_scope();
        let viewport = css::MediaViewport {
            width: view.width,
            height: view.height,
        };
        let limits = source.css_limits();
        let compute = |sheets: &[css::LinkedStylesheet<'_>]| match &scope {
            Some(scope) => cache.borrow_mut().compute_linked_with_options(
                scope,
                document,
                sheets,
                &[],
                css::CacheOptions {
                    limits,
                    viewport: Some(viewport),
                    cancel: None,
                },
            ),
            None => css::compute_linked_with_viewport(document, sheets, limits, viewport),
        };
        match compute(&linked) {
            Ok(style) => Ok((style, linked.len())),
            Err(_) if !linked.is_empty() => Ok((compute(&[]).map_err(|_| Error::Css)?, 0)),
            Err(_) => Err(Error::Css),
        }
    }
    fn load(
        source: &Source,
        view: Viewport,
        font: Option<&RasterFace>,
        cache: &RefCell<css::AuthorSheetCache>,
    ) -> Result<Self, Error> {
        let document = html::parse(source.html(), source.html_limits(), ScanMode::Auto)
            .map_err(|_| Error::Html)?;
        let (style, css_applied) = Self::responsive_style(source, &document, view, cache)?;
        let images = source
            .assets()
            .map(|a| a.decode(&document))
            .unwrap_or_default();
        let display = page_layout(&document, &style, view, source.layout_limits(), font)?;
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
            images,
            css_applied,
        })
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
struct HistoryEntry {
    page: Source,
    address: String,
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
    page_font: Option<Rc<RasterFace>>,
    css_cache: Rc<RefCell<css::AuthorSheetCache>>,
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
    /// Font-independent model for geometry-only tests and hosts that do not paint.
    pub fn new(size: SurfaceSize, dpi: Dpi) -> Result<Self, Error> {
        Self::new_with_font(size, dpi, None)
    }
    pub(crate) fn new_with_font(
        size: SurfaceSize,
        dpi: Dpi,
        page_font: Option<Rc<RasterFace>>,
    ) -> Result<Self, Error> {
        Self::new_with_font_and_cache(
            size,
            dpi,
            page_font,
            Rc::new(RefCell::new(css::AuthorSheetCache::default())),
        )
    }
    pub(crate) fn new_with_font_and_cache(
        size: SurfaceSize,
        dpi: Dpi,
        page_font: Option<Rc<RasterFace>>,
        css_cache: Rc<RefCell<css::AuthorSheetCache>>,
    ) -> Result<Self, Error> {
        let geometry = Geometry::new(size, dpi)?;
        let source = Source::Local(PageId::Home);
        let page = Page::load(&source, geometry.viewport, page_font.as_deref(), &css_cache)?;
        Ok(Self {
            page_font,
            css_cache,
            geometry,
            source: source.clone(),
            page,
            history: vec![HistoryEntry {
                page: source.clone(),
                address: source.address().to_owned(),
                scroll: Scroll::default(),
            }],
            history_index: 0,
            scroll: Scroll::default(),
            address: AddressEdit::new(source.address()),
            status: "Developer preview / local document / no scripts".into(),
            selected_hit: None,
        })
    }
    pub(crate) fn shared_css_cache(&self) -> Rc<RefCell<css::AuthorSheetCache>> {
        self.css_cache.clone()
    }
    pub fn css_cache_stats(&self) -> css::CacheStats {
        self.css_cache.borrow().stats()
    }
    pub fn image(&self, node: NodeId) -> Option<&space_browser_raster::Image> {
        self.page.images.get(&node).map(|p| p.as_ref())
    }
    pub fn applied_stylesheets(&self) -> usize {
        self.page.css_applied
    }
    pub fn decoded_image_nodes(&self) -> usize {
        self.page.images.len()
    }
    pub fn page_font(&self) -> Option<&Rc<RasterFace>> {
        self.page_font.as_ref()
    }
    pub fn geometry(&self) -> Geometry {
        self.geometry
    }
    pub fn page_id(&self) -> Option<PageId> {
        self.source.local()
    }
    pub fn committed_address(&self) -> &str {
        &self.history[self.history_index].address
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
        self.history
            .iter()
            .map(|h| h.page.bytes() + h.address.len().saturating_sub(h.page.address().len()))
            .sum()
    }
    fn loaded_status(&self) -> String {
        if self.is_remote() {
            format!(
                "{} / {} CSS, {} images applied",
                self.source.status(),
                self.page.css_applied,
                self.page.images.len()
            )
        } else {
            self.source.status()
        }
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
            // Stage both responsive cascade and paint using the same DOM,
            // source and decoded image ownership. Any failure leaves the
            // committed geometry/style/paint/scroll/history/selection intact.
            let (style, css_applied) = Page::responsive_style(
                &self.source,
                &self.page.document,
                geometry.viewport,
                &self.css_cache,
            )?;
            let display = page_layout(
                &self.page.document,
                &style,
                geometry.viewport,
                self.source.layout_limits(),
                self.page_font.as_deref(),
            )?;
            let scroll = display.clamp_scroll(self.scroll);
            let refresh_status =
                self.page.css_applied != css_applied && self.status == self.loaded_status();
            self.page.style = style;
            self.page.display = display;
            self.page.css_applied = css_applied;
            self.scroll = scroll;
            self.history[self.history_index].scroll = scroll;
            if refresh_status {
                self.status = self.loaded_status();
            }
        }
        if geometry != self.geometry {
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
        let page = Page::load(
            &source,
            self.geometry.viewport,
            self.page_font.as_deref(),
            &self.css_cache,
        )?;
        self.history[self.history_index].scroll = self.scroll;
        self.history.truncate(self.history_index + 1);
        if source.address() == self.committed_address() {
            self.history[self.history_index].page = source.clone();
        } else {
            self.history.push(HistoryEntry {
                page: source.clone(),
                address: source.address().to_owned(),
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
        self.address = AddressEdit::new(self.committed_address());
        self.selected_hit = None;
        self.status = self.loaded_status();
        Ok(())
    }
    /// Read-only candidate from the exact current painted remote document.
    /// A native user gesture must activate it; this does not trigger a fetch.
    pub fn remote_link_at(&self, x: i32, y: i32) -> Option<Result<RemoteLink, LinkError>> {
        self.remote_link_at_with(x, y, space_browser_network::resolve_user_link)
    }
    fn remote_link_at_with(
        &self,
        x: i32,
        y: i32,
        resolve: impl FnOnce(&str, &str) -> Result<LinkTarget, space_browser_network::FetchError>,
    ) -> Option<Result<RemoteLink, LinkError>> {
        if !self.is_remote() {
            return None;
        }
        let (x, y) = self.geometry.content_point(x, y)?;
        let result = remote_links::anchor_at(
            &self.page.document,
            &self.page.style,
            &self.page.display,
            self.scroll,
            x,
            y,
        )?;
        Some(result.and_then(|(node, href)| {
            resolve(self.source.address(), href)
                .map(|target| RemoteLink { node, target })
                .map_err(LinkError::Resolve)
        }))
    }
    /// Called only by native human UI after exact pointer activation. Fetch
    /// targets return to the existing single worker; fragment targets update
    /// real scroll and history locally without network or script dispatch.
    pub fn activate_remote_link(&mut self, x: i32, y: i32) -> Result<Option<String>, LinkError> {
        self.activate_remote_link_with(x, y, space_browser_network::resolve_user_link)
    }
    fn activate_remote_link_with(
        &mut self,
        x: i32,
        y: i32,
        resolve: impl FnOnce(&str, &str) -> Result<LinkTarget, space_browser_network::FetchError>,
    ) -> Result<Option<String>, LinkError> {
        let Some(link) = self.remote_link_at_with(x, y, resolve) else {
            return Ok(None);
        };
        match link?.target {
            LinkTarget::Fetch(address) => Ok(Some(address)),
            LinkTarget::Fragment { address, id } => {
                self.follow_fragment(address, &id)?;
                Ok(None)
            }
        }
    }
    /// Native typed address may scroll a verified same-document fragment.
    /// A different-document fragment cannot be silently stripped by fetch.
    pub fn activate_typed_fragment(&mut self, address: &str) -> Result<(), LinkError> {
        if !self.is_remote() {
            return Err(LinkError::Resolve(
                space_browser_network::FetchError::UnsupportedFragment,
            ));
        }
        match space_browser_network::resolve_user_link(self.source.address(), address)
            .map_err(LinkError::Resolve)?
        {
            LinkTarget::Fragment { address, id } => self.follow_fragment(address, &id),
            _ => Err(LinkError::Resolve(
                space_browser_network::FetchError::UnsupportedFragment,
            )),
        }
    }
    fn follow_fragment(&mut self, address: String, id: &str) -> Result<(), LinkError> {
        let scroll = remote_links::fragment_scroll(
            &self.page.document,
            &self.page.style,
            &self.page.display,
            id,
        )
        .ok_or(LinkError::MissingFragment)?;
        if self.source.bytes() + address.len().saturating_sub(self.source.address().len())
            > MAX_HISTORY_BYTES
        {
            return Err(LinkError::HistoryLimit);
        }
        self.history[self.history_index].scroll = self.scroll;
        if address != self.committed_address() {
            self.history.truncate(self.history_index + 1);
            self.history.push(HistoryEntry {
                page: self.source.clone(),
                address,
                scroll,
            });
            while self.history.len() > 1
                && (self.history.len() > MAX_HISTORY || self.history_bytes() > MAX_HISTORY_BYTES)
            {
                self.history.remove(0);
            }
            self.history_index = self.history.len() - 1;
        }
        self.scroll = scroll;
        self.history[self.history_index].scroll = scroll;
        self.address = AddressEdit::new(self.committed_address());
        self.selected_hit = None;
        self.status = "Static document fragment / no network request".into();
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
        self.address = AddressEdit::new(self.committed_address())
    }
    pub fn reload(&mut self) -> Result<(), Error> {
        let page = Page::load(
            &self.source,
            self.geometry.viewport,
            self.page_font.as_deref(),
            &self.css_cache,
        )?;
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
        let page = Page::load(
            &entry.page,
            self.geometry.viewport,
            self.page_font.as_deref(),
            &self.css_cache,
        )?;
        self.history[self.history_index].scroll = self.scroll;
        self.page = page;
        self.source = entry.page;
        self.history_index = index;
        self.scroll = self.page.display.clamp_scroll(entry.scroll);
        self.history[self.history_index].scroll = self.scroll;
        self.address = AddressEdit::new(self.committed_address());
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
                DrawKind::Text { .. } | DrawKind::GradientText { .. } => "text",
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
                matches!(
                    v.command.kind,
                    DrawKind::Text { .. } | DrawKind::GradientText { .. }
                ) && v.clip.width > 4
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
                .filter_map(|c| {
                    if let DrawKind::Text { content, .. } | DrawKind::GradientText { content, .. } =
                        c.kind
                    {
                        s.display().text(content)
                    } else {
                        None
                    }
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
#[cfg(test)]
mod remote_link_tests {
    use super::*;
    use crate::paint::{Canvas, Painter};
    use space_browser::layout::Color;
    use space_browser_network::{
        Media, Origin, Resource, ResourceKind, Scope, resolve_scoped_link,
    };
    fn browser() -> BrowserShell {
        BrowserShell::new(
            SurfaceSize {
                width: 1180,
                height: 760,
            },
            Dpi::from_scale(1.),
        )
        .unwrap()
    }
    fn document(url: &str, html: &str) -> RemoteSnapshot {
        let final_url = url.parse().unwrap();
        let origin = Origin::from_url(&final_url).unwrap();
        RemoteSnapshot::from_resource(Resource {
            final_url,
            origin,
            status: 200,
            redirect_count: 0,
            media: Media {
                essence: Some("text/html".into()),
                charset: Some("utf-8".into()),
                kind: ResourceKind::Html,
            },
            body: html.as_bytes().to_vec(),
        })
        .unwrap()
    }
    fn text_point(b: &BrowserShell, label: &str) -> Option<(i32, i32)> {
        let visible=b.display().visible(b.scroll()).find(|v|matches!(v.command.kind,DrawKind::Text{content,..}|DrawKind::GradientText{content,..} if b.display().text(content).is_some_and(|s|s.contains(label))))?;
        let r = b.geometry().content_pixels(visible.clip);
        Some((r.x + (r.width as i32 / 2), r.y + (r.height as i32 / 2)))
    }
    fn painted_font(shell: &Shell, label: &str) -> u32 {
        shell
            .display()
            .commands()
            .iter()
            .find_map(|command| match command.kind {
                DrawKind::Text {
                    content, font_px, ..
                } if shell
                    .display()
                    .text(content)
                    .is_some_and(|text| text.contains(label)) =>
                {
                    Some(font_px)
                }
                _ => None,
            })
            .expect("actual painted text")
    }
    #[test]
    fn actual_native_static_rounded_background_uses_final_css_geometry() {
        let mut b = browser();
        b.commit_static(document(
            "https://example.test/rounded-fixture",
            "<style>body{margin:0}div{width:20px;height:20px}#round{background:red;border-radius:10px}#square{background:blue;border-radius:1rem}</style><div id=round></div><div id=square></div><p>Fixture</p>",
        ))
        .unwrap();
        let painter = Painter::system().unwrap();
        for scale in [1.0, 1.5] {
            b.resize(
                SurfaceSize {
                    width: 800,
                    height: 600,
                },
                Dpi::from_scale(scale),
            )
            .unwrap();
            let mut canvas = Canvas::new(b.geometry().size).unwrap();
            painter.paint(&b, &mut canvas).unwrap();
            for (color, corner, has_metadata) in [
                (Color(255, 0, 0, 255), 0xffffff, true),
                (Color(0, 0, 255, 255), 0x0000ff, false),
            ] {
                let v = b
                    .display()
                    .visible(b.scroll())
                    .find(|v| v.command.kind == DrawKind::Fill(color))
                    .unwrap();
                assert_eq!(
                    b.display().rounded_background(v.command).is_some(),
                    has_metadata
                );
                let rect = b.geometry().content_pixels(v.viewport_rect);
                assert_eq!(rect.width, (20.0 * scale) as u32);
                assert_eq!(rect.height, (20.0 * scale) as u32);
                assert_eq!(canvas.pixel(rect.x as u32, rect.y as u32), Some(corner));
                let center =
                    (u32::from(color.0) << 16) | (u32::from(color.1) << 8) | u32::from(color.2);
                assert_eq!(
                    canvas.pixel(
                        rect.x as u32 + rect.width / 2,
                        rect.y as u32 + rect.height / 2
                    ),
                    Some(center)
                );
                // Paint-only change: the original rectangular core hit stays.
                assert_eq!(
                    b.display()
                        .hit_test(b.scroll(), v.viewport_rect.x, v.viewport_rect.y)
                        .unwrap()
                        .command
                        .node,
                    v.command.node
                );
            }
        }
    }

    #[test]
    fn local_responsive_resize_zoom_history_and_noop_share_current_document() {
        let dpi = Dpi::from_scale(1.0);
        let narrow = SurfaceSize {
            width: 411,
            height: 661,
        };
        let wide = SurfaceSize {
            width: 731,
            height: 661,
        };
        let mut s = Shell::new(narrow, dpi).unwrap();
        s.navigate(PageId::Layout).unwrap();
        assert_eq!(
            s.geometry().viewport,
            Viewport {
                width: 411,
                height: 587
            }
        );
        assert_eq!(painted_font(&s, "Layout laboratory"), 21);
        let doc = std::ptr::from_ref(s.document());
        let stats = s.css_cache_stats();
        let history = s.history.clone();
        let hit = s
            .display()
            .visible(s.scroll())
            .find(|v| {
                matches!(v.command.kind, DrawKind::Text { .. })
                    && v.clip.width > 0
                    && v.clip.height > 0
            })
            .unwrap();
        let pixel = s.geometry().content_pixels(hit.clip);
        s.selected_hit = s.hit_content(pixel.x, pixel.y);
        assert!(s.selected_hit.is_some());
        s.resize(narrow, dpi).unwrap();
        assert_eq!(s.css_cache_stats(), stats);
        assert_eq!(s.history, history);
        assert!(s.selected_hit.is_some());
        s.resize(wide, dpi).unwrap();
        assert_eq!(
            s.geometry().viewport,
            Viewport {
                width: 731,
                height: 587
            }
        );
        assert_eq!(painted_font(&s, "Layout laboratory"), 29);
        assert_eq!(std::ptr::from_ref(s.document()), doc);
        assert!(s.selected_hit.is_none());
        assert_eq!(s.history.len(), history.len());
        s.scroll_by(0, 200);
        s.set_zoom(175).unwrap();
        assert_eq!(s.geometry().viewport.width, 417);
        assert_eq!(painted_font(&s, "Layout laboratory"), 21);
        assert_eq!(std::ptr::from_ref(s.document()), doc);
        let hits = s.css_cache_stats().hits;
        s.set_zoom(100).unwrap();
        assert_eq!(painted_font(&s, "Layout laboratory"), 29);
        assert!(s.css_cache_stats().hits > hits);
        let scroll = s.scroll();
        s.navigate(PageId::Guide).unwrap();
        assert!(s.back().unwrap());
        assert_eq!(s.page_id(), Some(PageId::Layout));
        assert_eq!(s.scroll(), scroll);
        assert_eq!(painted_font(&s, "Layout laboratory"), 29);
        s.reload().unwrap();
        assert_eq!(painted_font(&s, "Layout laboratory"), 29);
        assert_eq!(s.scroll(), scroll);
    }
    #[test]
    fn responsive_layout_refusal_keeps_committed_geometry_style_paint_history_and_hit() {
        let dpi = Dpi::from_scale(1.0);
        let mut s = Shell::new(
            SurfaceSize {
                width: 411,
                height: 661,
            },
            dpi,
        )
        .unwrap();
        s.commit_static(document("https://example.test/fixture", r#"<style>body{margin:0}p{font-size:12px} .overflow{background-color:#ccc} @media (width >= 900px){p{font-size:32px}.overflow{height:60000px}}</style><p>Responsive text</p><div style='height:800px;background-color:#f0f0f0'>Spacer</div><div class='overflow'>One</div><div class='overflow'>Two</div>"#)).unwrap();
        s.scroll_by(0, 140);
        let geometry = s.geometry();
        let scroll = s.scroll();
        let history = s.history.clone();
        let address = s.address.clone();
        let status = s.status.clone();
        let identity = std::ptr::from_ref(s.document());
        let commands = s.display().commands().to_vec();
        let style = s.page.style.stats();
        let actual = s.display().visible(s.scroll()).next().unwrap();
        let pixel = geometry.content_pixels(actual.clip);
        s.selected_hit = s.hit_content(pixel.x, pixel.y);
        let selected = s.selected_hit;
        assert!(selected.is_some());
        assert_eq!(painted_font(&s, "Responsive text"), 12);
        assert_eq!(
            s.resize(
                SurfaceSize {
                    width: 1000,
                    height: 661
                },
                dpi
            ),
            Err(Error::Layout)
        );
        assert_eq!(s.geometry(), geometry);
        assert_eq!(s.scroll(), scroll);
        assert_eq!(s.history, history);
        assert_eq!(s.address, address);
        assert_eq!(s.status, status);
        assert_eq!(std::ptr::from_ref(s.document()), identity);
        assert_eq!(s.display().commands(), commands.as_slice());
        assert_eq!(s.page.style.stats(), style);
        assert_eq!(s.selected_hit, selected);
        assert_eq!(painted_font(&s, "Responsive text"), 12);
        assert_eq!(s.applied_stylesheets(), 0);
    }
    #[test]
    fn public_painted_anchor_only_and_forbidden_actions_are_inert() {
        let mut b = browser();
        b.commit_static(document("https://example.com/dir/page",r#"<html><head><base href='https://wrong.example/'></head><body><p><a href='../next?q=1'><span>ActualLink</span></a></p><p><a href='local:guide'>LocalForbidden</a></p><p><a href='javascript:alert(1)'>ScriptForbidden</a></p><p><a href='data:text/plain,x'>DataForbidden</a></p><p><a href='file:///tmp/x'>FileForbidden</a></p><p><a href='https://127.0.0.1/x'>PrivateForbidden</a></p><p><a href='/x' download>DownloadForbidden</a></p><p><a href='/x' target='_blank'>TargetForbidden</a></p><p onclick='never()'><a href='/x'>HandlerForbidden</a></p><p><a href='/x' ping='/track'>PingForbidden</a></p><p><a href='/x' aria-disabled='true'>DisabledForbidden</a></p><p><a href='/x' style='visibility:hidden'>HiddenForbidden</a></p><p>NoLink</p></body></html>"#)).unwrap();
        let p = text_point(&b, "ActualLink").unwrap();
        assert_eq!(b.pointer_move(p.0, p.1).1, CursorHint::Pointer);
        let link = b.remote_link_at(p.0, p.1).unwrap().unwrap();
        assert_eq!(
            link.target,
            LinkTarget::Fetch("https://example.com/next?q=1".into())
        );
        assert_eq!(
            b.activate_remote_link(p.0, p.1).unwrap(),
            Some("https://example.com/next?q=1".into())
        );
        assert_eq!(b.committed_address(), "https://example.com/dir/page"); // no implicit fetch/commit
        for label in [
            "LocalForbidden",
            "ScriptForbidden",
            "DataForbidden",
            "FileForbidden",
            "PrivateForbidden",
            "DownloadForbidden",
            "TargetForbidden",
            "HandlerForbidden",
            "PingForbidden",
            "DisabledForbidden",
            "HiddenForbidden",
        ] {
            if let Some(p) = text_point(&b, label) {
                assert_ne!(b.pointer_move(p.0, p.1).1, CursorHint::Pointer);
                assert!(
                    !b.remote_link_at(p.0, p.1).is_some_and(|r| r.is_ok()),
                    "accepted {label}"
                );
            }
        }
        let p = text_point(&b, "NoLink").unwrap();
        assert!(b.remote_link_at(p.0, p.1).is_none());
        assert!(b.remote_link_at(10, 10).is_none());
    }
    #[test]
    fn fragment_uses_actual_target_geometry_and_history_without_network() {
        let mut b = browser();
        b.commit_static(document("https://example.com/page",r#"<html><body><p><a href='#part'>JumpToPart</a></p><div style='height:1200px'>Spacer</div><h2 id='part'>RealDestination</h2><p>After</p><div style='height:800px'>More</div><div hidden id='hidden'>Hidden</div><p id='dupe'>A</p><p id='dupe'>B</p></body></html>"#)).unwrap();
        let p = text_point(&b, "JumpToPart").unwrap();
        assert_eq!(b.activate_remote_link(p.0, p.1).unwrap(), None);
        assert!(b.scroll().y > 900);
        assert_eq!(b.committed_address(), "https://example.com/page#part");
        let scroll = b.scroll();
        assert!(text_point(&b, "RealDestination").is_some());
        assert!(b.back().unwrap());
        assert_eq!(b.scroll().y, 0);
        assert_eq!(b.committed_address(), "https://example.com/page");
        assert!(b.forward().unwrap());
        assert_eq!(b.scroll(), scroll);
        assert_eq!(b.committed_address(), "https://example.com/page#part");
        b.reload().unwrap();
        assert_eq!(b.scroll(), scroll);
        let len = b.history_len();
        for bad in [
            "https://example.com/page#missing",
            "https://example.com/page#hidden",
            "https://example.com/page#dupe",
            "https://example.com/other#part",
        ] {
            assert!(b.activate_typed_fragment(bad).is_err());
            assert_eq!(b.history_len(), len);
            assert_eq!(b.scroll(), scroll);
        }
        b.activate_typed_fragment("https://example.com/page#")
            .unwrap();
        assert_eq!(b.scroll(), Scroll::default());
        assert_eq!(b.committed_address(), "https://example.com/page#");
        assert!(b.history_bytes() <= MAX_HISTORY_BYTES);
    }
    #[tokio::test]
    async fn scoped_real_http_redirect_paint_click_second_page_and_history() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let start = format!("{base}/start");
        let second = format!("{base}/next?q=1");
        let server = tokio::spawn(async move {
            for i in 0..3 {
                let (mut client, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.windows(4).any(|s| s == b"\r\n\r\n") && request.len() < 4096 {
                    let mut buf = [0; 512];
                    let n = client.read(&mut buf).await.unwrap();
                    assert!(n > 0);
                    request.extend_from_slice(&buf[..n]);
                }
                let request = String::from_utf8_lossy(&request);
                let (path, status, extra, body) = match i {
                    0 => ("/start", "302 Found", "Location: /dir/index\r\n", ""),
                    1 => (
                        "/dir/index",
                        "200 OK",
                        "",
                        "<html><head><title>First actual page</title></head><body><p><a href='../next?q=1'>FollowActualLink</a></p></body></html>",
                    ),
                    _ => (
                        "/next?q=1",
                        "200 OK",
                        "",
                        "<html><head><title>Second actual page</title></head><body><p>Second actual HTTP bytes</p></body></html>",
                    ),
                };
                assert!(
                    request.starts_with(&format!("GET {path} HTTP/")),
                    "wrong fixture request path"
                );
                let header = format!(
                    "HTTP/1.1 {status}\r\n{extra}Content-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                client.write_all(header.as_bytes()).await.unwrap();
                client.write_all(body.as_bytes()).await.unwrap();
            }
        });
        let mut scope = Scope::new();
        scope.allow_exact_loopback(&start).unwrap();
        let resource = space_browser_network::fetch(&scope, &start, static_page::fetch_limits())
            .await
            .unwrap();
        assert_eq!(resource.final_url.as_str(), format!("{base}/dir/index"));
        let mut b = browser();
        b.commit_static(RemoteSnapshot::from_resource(resource).unwrap())
            .unwrap();
        let painter = Painter::system().unwrap();
        let mut frame = Canvas::new(b.geometry().size).unwrap();
        assert!(painter.paint(&b, &mut frame).unwrap().glyphs > 0);
        let first_hash = frame.digest();
        let p = text_point(&b, "FollowActualLink").unwrap();
        assert!(b.remote_link_at(p.0, p.1).unwrap().is_err()); // production public boundary remains strict
        let requested = b
            .activate_remote_link_with(p.0, p.1, |base, href| {
                resolve_scoped_link(&scope, base, href)
            })
            .unwrap()
            .unwrap();
        assert_eq!(requested, second);
        let next = space_browser_network::fetch(&scope, &requested, static_page::fetch_limits())
            .await
            .unwrap();
        b.commit_static(RemoteSnapshot::from_resource(next).unwrap())
            .unwrap();
        server.await.unwrap();
        assert_eq!(b.title(), "Second actual page");
        assert_eq!(b.committed_address(), second);
        assert!(painter.paint(&b, &mut frame).unwrap().glyphs > 0);
        assert_ne!(first_hash, frame.digest());
        assert!(b.back().unwrap());
        assert_eq!(b.title(), "First actual page");
        assert!(b.forward().unwrap());
        assert_eq!(b.title(), "Second actual page");
        assert!(
            space_browser_network::fetch_user_navigation(&start, static_page::fetch_limits())
                .await
                .is_err()
        );
    }
    #[tokio::test]
    async fn scoped_static_assets_paint_and_reuse_cache_in_source_order() {
        use space_browser_network::Scope;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/page", server.local_addr().unwrap());
        let serve = tokio::spawn(async move {
            let mut paths = std::collections::BTreeSet::new();
            let mut linked_css = String::from(
                "@import url('/never.css');p{color:green;font-size:12px}img{width:40px;height:40px}@media (width <= 600px){p{font-size:clamp(16px,5vw,36px)}img{width:80px;height:40px;object-fit:contain;object-position:top left}}@media (width <= 300px){",
            );
            // Below 300 CSS px, matching these rules exceeds the existing
            // remote rule cap. Inactive block remains small and inert otherwise.
            for _ in 0..1100 {
                linked_css.push_str("p{color:red}");
            }
            linked_css.push('}');
            for _ in 0..3 {
                let (mut client, _) = server.accept().await.unwrap();
                let mut req = Vec::new();
                while !req.windows(4).any(|s| s == b"\r\n\r\n") && req.len() < 4096 {
                    let mut buf = [0; 512];
                    let n = client.read(&mut buf).await.unwrap();
                    assert!(n > 0);
                    req.extend_from_slice(&buf[..n]);
                }
                let req = String::from_utf8_lossy(&req);
                let path = req.split_whitespace().nth(1).unwrap();
                assert!(paths.insert(path.to_owned()));
                let (mime,body):(&str,&[u8])=match path {
                    "/page" => ("text/html; charset=utf-8", b"<!doctype html><style>p{color:red}</style><link rel=stylesheet href='/style.css'><style>p{color:blue}</style><p>Target</p><img src='/pixel.png' width='40' height='40'>"),
                    "/style.css" => ("text/css; charset=utf-8",linked_css.as_bytes()),
                    "/pixel.png" => ("image/png",include_bytes!("../../raster/fixtures/rgba.png")),
                    _=>panic!("unexpected resource"),
                };
                client.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).as_bytes()).await.unwrap();
                client.write_all(body).await.unwrap();
            }
            assert_eq!(paths.len(), 3);
        });
        let mut scope = Scope::new();
        scope.allow_exact_loopback(&address).unwrap();
        let response = space_browser_network::fetch(&scope, &address, static_page::fetch_limits())
            .await
            .unwrap();
        let snapshot = static_assets::load_scoped_fixture(response, 1)
            .await
            .unwrap();
        serve.await.unwrap();
        let mut b = browser();
        b.commit_static(snapshot).unwrap();
        assert_eq!(b.applied_stylesheets(), 1);
        assert_eq!(b.decoded_image_nodes(), 1);
        let painter = Painter::system().unwrap();
        let mut frame = Canvas::new(b.geometry().size).unwrap();
        assert!(painter.paint(&b, &mut frame).unwrap().glyphs > 0);
        let mut rendered_image = false;
        for v in b.display().visible(b.scroll()) {
            if let Some(image) = b.image(v.command.node) {
                let rect = b.geometry().content_pixels(v.viewport_rect);
                for (i, pixel) in image.rgba().as_chunks::<4>().0.iter().enumerate() {
                    if pixel[3] != 255 {
                        continue;
                    }
                    let sx = i % (image.width() as usize);
                    let sy = i / (image.width() as usize);
                    let x = rect.x as usize
                        + (2 * sx + 1) * (rect.width as usize) / (2 * image.width() as usize);
                    let y = rect.y as usize
                        + (2 * sy + 1) * (rect.height as usize) / (2 * image.height() as usize);
                    let expected = (u32::from(pixel[0]) << 16)
                        | (u32::from(pixel[1]) << 8)
                        | u32::from(pixel[2]);
                    assert_eq!(
                        frame.pixels()[y * b.geometry().size.width as usize + x] & 0xffffff,
                        expected
                    );
                    rendered_image = true;
                    break;
                }
            }
        }
        assert!(rendered_image);
        // The loopback server and exact three requests have already finished.
        // Use the committed borrowed CSS and retain the actual decoded Arc
        // and parsed document while changing only the responsive viewport.
        let image_node = *b.page.images.keys().next().unwrap();
        let decoded = b.page.images[&image_node].clone();
        let doc = std::ptr::from_ref(b.document());
        let geometry = b.geometry();
        let dpi = Dpi::from_scale(1.0);
        assert_eq!(painted_font(&b, "Target"), 12);
        b.resize(
            SurfaceSize {
                width: 411,
                height: 661,
            },
            dpi,
        )
        .unwrap();
        assert_eq!(painted_font(&b, "Target"), 21);
        assert_eq!(b.applied_stylesheets(), 1);
        assert_eq!(std::ptr::from_ref(b.document()), doc);
        assert!(Arc::ptr_eq(&decoded, &b.page.images[&image_node]));
        // The same committed image now uses the linked stylesheet's bounded
        // fit metadata. Verify the actual native painter, not a geometry proxy.
        let image_command = b
            .display()
            .visible(b.scroll())
            .find(|v| {
                v.command.node == image_node
                    && matches!(v.command.kind, DrawKind::ImagePlaceholder { .. })
            })
            .unwrap();
        let DrawKind::ImagePlaceholder { fit, position, .. } = image_command.command.kind else {
            unreachable!()
        };
        assert_eq!(fit, space_browser::image_fit::Fit::Contain);
        assert_eq!(
            position,
            space_browser::image_fit::Position::parse("top left").unwrap()
        );
        let rect = b.geometry().content_pixels(image_command.viewport_rect);
        assert_eq!((rect.width, rect.height), (80, 40));
        let mut frame = Canvas::new(b.geometry().size).unwrap();
        painter.paint(&b, &mut frame).unwrap();
        assert_eq!(
            frame.pixel(rect.x as u32 + 10, rect.y as u32 + 10),
            Some(0xff0000)
        );
        assert_eq!(
            frame.pixel(rect.x as u32 + 60, rect.y as u32 + 10),
            Some(0xffffff)
        );
        b.set_zoom(200).unwrap();
        assert_eq!(b.geometry().viewport.width, 205);
        assert_eq!(painted_font(&b, "Target"), 16);
        assert_eq!(
            b.applied_stylesheets(),
            0,
            "linked rule budget falls back to actual embedded styles"
        );
        assert_eq!(std::ptr::from_ref(b.document()), doc);
        assert!(Arc::ptr_eq(&decoded, &b.page.images[&image_node]));
        b.set_zoom(100).unwrap();
        assert_eq!(b.applied_stylesheets(), 1);
        assert_eq!(painted_font(&b, "Target"), 21);
        let before_wide = b.css_cache_stats().hits;
        b.resize(geometry.size, geometry.dpi).unwrap();
        assert_eq!(painted_font(&b, "Target"), 12);
        assert!(b.css_cache_stats().hits > before_wide);
        assert!(Arc::ptr_eq(&decoded, &b.page.images[&image_node]));
        let hits = b.css_cache_stats().hits;
        b.reload().unwrap();
        assert!(b.css_cache_stats().hits > hits);
        b.back().unwrap();
        b.forward().unwrap();
        assert_eq!(b.applied_stylesheets(), 1);
        assert_eq!(b.decoded_image_nodes(), 1);
        assert!(
            space_browser_network::fetch_user_navigation(&address, static_page::fetch_limits())
                .await
                .is_err()
        );
    }
}
