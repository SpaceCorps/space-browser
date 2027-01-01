//! Actual bounded browser tabs and modern native chrome hit regions.
//! No fake tab controls: each tab owns its own document/history/scroll/zoom.
use crate::{Dpi, Error, Geometry, PageId, Shell, SurfaceSize, TAB_STRIP_HEIGHT, contains};
use space_browser::layout::{self, Rect};
use space_browser_text_shaping::raster_face::RasterFace;
use std::{
    ops::{Deref, DerefMut},
    rc::Rc,
};
pub const MAX_TABS: usize = 8;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChromeTarget {
    Tab(usize),
    CloseTab(usize),
    NewTab,
    Back,
    Forward,
    Reload,
    Home,
    Address,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CursorHint {
    Default,
    Pointer,
    Text,
}
#[derive(Clone, Copy, Debug)]
pub struct TabChrome {
    pub body: Rect,
    pub icon: Rect,
    pub label: Rect,
    pub close: Option<Rect>,
}
#[derive(Clone, Debug)]
pub struct BrowserChrome {
    pub strip: Rect,
    pub toolbar: Rect,
    pub tabs: Vec<TabChrome>,
    pub new_tab: Rect,
    pub back: Rect,
    pub forward: Rect,
    pub reload: Rect,
    pub home: Rect,
    pub address: Rect,
    pub badge: Option<Rect>,
}
impl BrowserChrome {
    pub fn new(geometry: Geometry, count: usize) -> Self {
        let d = geometry.dpi;
        let w = geometry.chrome_width();
        let count = count.clamp(1, MAX_TABS);
        let rect = |x: i32, y: i32, width: i32, height: i32| {
            d.rect(Rect {
                x,
                y,
                width: width.max(0) as u32,
                height: height.max(0) as u32,
            })
        };
        let strip = rect(0, 0, w, TAB_STRIP_HEIGHT as i32);
        let toolbar = rect(
            0,
            TAB_STRIP_HEIGHT as i32,
            w,
            crate::CHROME_HEIGHT as i32 - TAB_STRIP_HEIGHT as i32,
        );
        // All real tabs remain reachable even at the smallest supported window.
        // Very narrow tabs expose icon only; Ctrl+W always closes the active tab.
        let tab_w = ((w - 8 - 44 - 8) / count as i32 - 3).clamp(28, 224);
        let mut tabs = Vec::with_capacity(count);
        for i in 0..count {
            let x = 8 + i as i32 * (tab_w + 3);
            let body = rect(x, 0, tab_w, 24);
            let compact = tab_w < 70;
            let close = (!compact).then(|| rect(x + tab_w - 28, 0, 24, 24));
            let icon = if compact {
                rect(x + (tab_w - 16) / 2, 4, 16, 16)
            } else {
                rect(x + 10, 4, 16, 16)
            };
            let label = if compact {
                rect(x, 0, 0, 24)
            } else {
                rect(x + 32, 0, tab_w - 32 - 30, 24)
            };
            tabs.push(TabChrome {
                body,
                icon,
                label,
                close,
            });
        }
        let end = 8 + count as i32 * (tab_w + 3);
        let new_tab = rect(end + 2, 0, 26, 24);
        let button = |x: i32| rect(x, 25, 30, 30);
        let badge_w = if w >= 675 { 124 } else { 0 };
        let address = rect(144, 26, (w - 144 - 10 - badge_w).max(85), 28);
        let badge = (badge_w > 0).then(|| rect(w - badge_w, 28, badge_w - 10, 24));
        Self {
            strip,
            toolbar,
            tabs,
            new_tab,
            back: button(4),
            forward: button(38),
            reload: button(72),
            home: button(106),
            address,
            badge,
        }
    }
    pub fn target(&self, x: i32, y: i32) -> Option<ChromeTarget> {
        for (i, t) in self.tabs.iter().enumerate() {
            if t.close.is_some_and(|r| contains(r, x, y)) {
                return Some(ChromeTarget::CloseTab(i));
            }
            if contains(t.body, x, y) {
                return Some(ChromeTarget::Tab(i));
            }
        }
        if contains(self.new_tab, x, y) {
            return Some(ChromeTarget::NewTab);
        }
        for (r, t) in [
            (self.back, ChromeTarget::Back),
            (self.forward, ChromeTarget::Forward),
            (self.reload, ChromeTarget::Reload),
            (self.home, ChromeTarget::Home),
            (self.address, ChromeTarget::Address),
        ] {
            if contains(r, x, y) {
                return Some(t);
            }
        }
        None
    }
}
/// One live tab collection per actual desktop window. Inactive tabs retain
/// their own immutable document, history and scroll; relayout on activation
/// only if the physical viewport/DPI changed in the meantime.
pub struct BrowserShell {
    tabs: Vec<Shell>,
    active: usize,
    hovered: Option<ChromeTarget>,
    keyboard_focus: Option<ChromeTarget>,
}
impl Deref for BrowserShell {
    type Target = Shell;
    fn deref(&self) -> &Shell {
        &self.tabs[self.active]
    }
}
impl DerefMut for BrowserShell {
    fn deref_mut(&mut self) -> &mut Shell {
        &mut self.tabs[self.active]
    }
}
impl BrowserShell {
    pub fn new(size: SurfaceSize, dpi: Dpi) -> Result<Self, Error> {
        Self::build(size, dpi, None)
    }
    /// Real page measurement and painting share one trusted, host-selected face.
    pub fn with_font(size: SurfaceSize, dpi: Dpi, font: Rc<RasterFace>) -> Result<Self, Error> {
        Self::build(size, dpi, Some(font))
    }
    fn build(size: SurfaceSize, dpi: Dpi, font: Option<Rc<RasterFace>>) -> Result<Self, Error> {
        Ok(Self {
            tabs: vec![Shell::new_with_font(size, dpi, font)?],
            active: 0,
            hovered: None,
            keyboard_focus: None,
        })
    }
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }
    pub fn active_index(&self) -> usize {
        self.active
    }
    pub fn tabs(&self) -> &[Shell] {
        &self.tabs
    }
    pub fn tab_title(&self, i: usize) -> Option<&str> {
        self.tabs.get(i).map(|t| {
            t.title()
                .strip_prefix("Space Browser | ")
                .unwrap_or(t.title())
        })
    }
    pub fn chrome(&self) -> BrowserChrome {
        BrowserChrome::new(self.geometry(), self.tab_count())
    }
    pub fn hovered(&self) -> Option<ChromeTarget> {
        self.hovered
    }
    pub fn keyboard_focus(&self) -> Option<ChromeTarget> {
        self.keyboard_focus
    }
    pub fn can_new_tab(&self) -> bool {
        self.tabs.len() < MAX_TABS
    }
    pub fn target_enabled(&self, target: ChromeTarget) -> bool {
        match target {
            ChromeTarget::Back => self.can_back(),
            ChromeTarget::Forward => self.can_forward(),
            ChromeTarget::NewTab => self.can_new_tab(),
            _ => true,
        }
    }
    pub fn resize(&mut self, size: SurfaceSize, dpi: Dpi) -> Result<(), Error> {
        self.tabs[self.active].resize(size, dpi)?;
        self.hovered = None;
        Ok(())
    }
    pub fn new_tab(&mut self) -> Result<bool, Error> {
        if !self.can_new_tab() {
            self.status = "Local preview tab limit reached".into();
            return Ok(false);
        }
        let g = self.geometry();
        let tab = Shell::new_with_font_and_cache(
            g.size,
            g.dpi,
            self.page_font().cloned(),
            self.shared_css_cache(),
        )?;
        self.blur_address();
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.hovered = None;
        self.focus_address();
        Ok(true)
    }
    pub fn open_tab(&mut self, page: PageId) -> Result<bool, Error> {
        if !self.can_new_tab() {
            self.status = "Local preview tab limit reached".into();
            return Ok(false);
        }
        let g = self.geometry();
        let mut tab = Shell::new_with_font_and_cache(
            g.size,
            g.dpi,
            self.page_font().cloned(),
            self.shared_css_cache(),
        )?;
        if page != PageId::Home {
            tab.navigate(page)?;
        }
        self.blur_address();
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.hovered = None;
        self.keyboard_focus = None;
        Ok(true)
    }
    pub fn select_tab(&mut self, index: usize) -> Result<bool, Error> {
        if index >= self.tabs.len() || index == self.active {
            return Ok(false);
        }
        let g = self.geometry();
        self.tabs[index].resize(g.size, g.dpi)?;
        self.blur_address();
        self.active = index;
        self.hovered = None;
        self.keyboard_focus = None;
        self.blur_address();
        Ok(true)
    }
    pub fn cycle_tab(&mut self, backward: bool) -> Result<bool, Error> {
        let n = self.tabs.len();
        let target = if backward {
            (self.active + n - 1) % n
        } else {
            (self.active + 1) % n
        };
        self.select_tab(target)
    }
    pub fn close_tab(&mut self, index: usize) -> Result<bool, Error> {
        if index >= self.tabs.len() {
            return Ok(false);
        }
        if self.tabs.len() == 1 {
            let g = self.geometry();
            let replacement = Shell::new_with_font_and_cache(
                g.size,
                g.dpi,
                self.page_font().cloned(),
                self.shared_css_cache(),
            )?;
            self.tabs[0] = replacement;
            self.active = 0;
            self.hovered = None;
            self.keyboard_focus = None;
            return Ok(true);
        }
        if index == self.active {
            let neighbor = if index + 1 < self.tabs.len() {
                index + 1
            } else {
                index - 1
            };
            let g = self.geometry();
            self.tabs[neighbor].resize(g.size, g.dpi)?;
            self.active = neighbor;
        }
        self.tabs.remove(index);
        if index < self.active {
            self.active -= 1;
        }
        self.hovered = None;
        self.keyboard_focus = None;
        self.blur_address();
        Ok(true)
    }
    pub fn close_active(&mut self) -> Result<bool, Error> {
        self.close_tab(self.active)
    }
    pub fn pointer_move(&mut self, x: i32, y: i32) -> (bool, CursorHint) {
        let target = self.chrome().target(x, y);
        let hint = match target {
            Some(ChromeTarget::Address) => CursorHint::Text,
            Some(t) if self.target_enabled(t) => CursorHint::Pointer,
            _ => {
                if self.is_remote() && self.remote_link_at(x, y).is_some_and(|r| r.is_ok()) {
                    CursorHint::Pointer
                } else if !self.is_remote()
                    && let Some((vx, vy)) = self.geometry().content_point(x, y)
                    && layout::local_anchor_at(
                        self.document(),
                        self.display(),
                        self.scroll(),
                        vx,
                        vy,
                    )
                    .is_some_and(|a| matches!(a.page_id, "home" | "layout" | "guide"))
                {
                    CursorHint::Pointer
                } else {
                    CursorHint::Default
                }
            }
        };
        let changed = target != self.hovered;
        self.hovered = target;
        (changed, hint)
    }
    fn blur_address(&mut self) {
        let a = &mut self.tabs[self.active].address;
        a.focused = false;
        a.selected_all = false
    }
    pub fn focus_address(&mut self) {
        self.keyboard_focus = Some(ChromeTarget::Address);
        self.address.focus(true)
    }
    pub fn clear_keyboard_focus(&mut self) {
        self.keyboard_focus = None;
        self.blur_address()
    }
    pub fn focus_next(&mut self, backward: bool) {
        let c = self.chrome();
        let mut targets = Vec::new();
        for (i, t) in c.tabs.iter().enumerate() {
            targets.push(ChromeTarget::Tab(i));
            if t.close.is_some() {
                targets.push(ChromeTarget::CloseTab(i))
            }
        }
        targets.extend(
            [
                ChromeTarget::NewTab,
                ChromeTarget::Back,
                ChromeTarget::Forward,
                ChromeTarget::Reload,
                ChromeTarget::Home,
                ChromeTarget::Address,
            ]
            .into_iter()
            .filter(|&t| self.target_enabled(t)),
        );
        let current = if self.address.focused {
            Some(ChromeTarget::Address)
        } else {
            self.keyboard_focus
        };
        let next = if let Some(i) = current.and_then(|t| targets.iter().position(|&x| x == t)) {
            if backward {
                (i + targets.len() - 1) % targets.len()
            } else {
                (i + 1) % targets.len()
            }
        } else if backward {
            targets.len() - 1
        } else {
            0
        };
        let target = targets[next];
        self.blur_address();
        self.keyboard_focus = Some(target);
        if target == ChromeTarget::Address {
            self.address.focus(true)
        }
    }
    pub fn activate_focus(&mut self) -> Result<bool, Error> {
        let Some(t) = self.keyboard_focus else {
            return Ok(false);
        };
        if t == ChromeTarget::Address || !self.target_enabled(t) {
            return Ok(false);
        }
        self.activate_target(t)?;
        if matches!(
            t,
            ChromeTarget::Back | ChromeTarget::Forward | ChromeTarget::Reload | ChromeTarget::Home
        ) {
            self.keyboard_focus = Some(t)
        }
        Ok(true)
    }
    fn activate_target(&mut self, target: ChromeTarget) -> Result<(), Error> {
        if !self.target_enabled(target) {
            return Ok(());
        }
        if target != ChromeTarget::Address {
            self.blur_address();
        }
        match target {
            ChromeTarget::Tab(i) => {
                self.select_tab(i)?;
            }
            ChromeTarget::CloseTab(i) => {
                self.close_tab(i)?;
            }
            ChromeTarget::NewTab => {
                self.new_tab()?;
            }
            ChromeTarget::Back => {
                self.back()?;
            }
            ChromeTarget::Forward => {
                self.forward()?;
            }
            ChromeTarget::Reload => self.reload()?,
            ChromeTarget::Home => self.navigate(PageId::Home)?,
            ChromeTarget::Address => self.focus_address(),
        }
        Ok(())
    }
    pub fn click(&mut self, x: i32, y: i32) -> Result<(), Error> {
        self.keyboard_focus = None;
        if let Some(target) = self.chrome().target(x, y) {
            return self.activate_target(target);
        }
        self.tabs[self.active].click(x, y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Dpi, SurfaceSize,
        paint::{Canvas, Painter},
    };
    const DIM: SurfaceSize = SurfaceSize {
        width: 1180,
        height: 760,
    };
    fn browser() -> BrowserShell {
        BrowserShell::new(DIM, Dpi::from_scale(1.)).unwrap()
    }
    fn center(r: Rect) -> (i32, i32) {
        (r.x + r.width as i32 / 2, r.y + r.height as i32 / 2)
    }
    #[test]
    fn compact_chrome_uses_exactly_fifty_six_logical_pixels_at_fractional_dpi() {
        let mut b = browser();
        assert_eq!(b.geometry().content_top, 56);
        assert_eq!(b.geometry().viewport.height, 686);
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let dpi = Dpi::from_scale(scale);
            b.resize(
                SurfaceSize {
                    width: dpi.px(1180) as u32,
                    height: dpi.px(760) as u32,
                },
                dpi,
            )
            .unwrap();
            let g = b.geometry();
            let c = b.chrome();
            assert_eq!(g.content_top, dpi.px(56));
            assert_eq!(c.strip.height, dpi.px(24) as u32);
            for (r, target) in [
                (c.tabs[0].close.unwrap(), ChromeTarget::CloseTab(0)),
                (c.new_tab, ChromeTarget::NewTab),
                (c.address, ChromeTarget::Address),
                (c.back, ChromeTarget::Back),
                (c.forward, ChromeTarget::Forward),
                (c.reload, ChromeTarget::Reload),
                (c.home, ChromeTarget::Home),
            ] {
                assert!(r.height >= dpi.px(24) as u32);
                assert!(r.y + r.height as i32 <= g.content_top);
                assert_eq!(c.target(center(r).0, center(r).1), Some(target));
            }
            assert_eq!(g.content_point(0, g.content_top), Some((0, 0)));
            assert_eq!(g.content_point(0, g.content_top - 1), None);
        }
    }
    #[test]
    fn every_tab_has_real_independent_history_scroll_and_zoom() {
        let mut b = browser();
        b.open_tab(PageId::Guide).unwrap();
        b.set_zoom(125).unwrap();
        b.scroll_by(0, 320);
        let y = b.scroll().y;
        assert!(y > 0);
        assert_eq!(b.active_index(), 1);
        assert_eq!(b.tab_count(), 2);
        assert!(b.can_back());
        assert_eq!(b.geometry().zoom_percent, 125);
        b.select_tab(0).unwrap();
        assert_eq!(b.page_id(), Some(PageId::Home));
        assert_eq!(b.geometry().zoom_percent, 100);
        assert!(!b.can_back());
        assert_eq!(b.scroll().y, 0);
        b.select_tab(1).unwrap();
        assert_eq!(b.page_id(), Some(PageId::Guide));
        assert_eq!(b.scroll().y, y);
        assert_eq!(b.geometry().zoom_percent, 125);
        b.back().unwrap();
        assert_eq!(b.page_id(), Some(PageId::Home));
        b.forward().unwrap();
        assert_eq!(b.scroll().y, y);
        b.close_active().unwrap();
        assert_eq!(b.tab_count(), 1);
        assert_eq!(b.page_id(), Some(PageId::Home));
        assert_eq!(b.geometry().zoom_percent, 100);
    }
    #[test]
    fn actual_tab_click_targets_new_switch_close_and_disabled_controls() {
        let mut b = browser();
        let c = b.chrome();
        let (x, y) = center(c.back);
        b.click(x, y).unwrap();
        assert_eq!(b.history_len(), 1);
        assert!(!b.target_enabled(ChromeTarget::Back));
        let (x, y) = center(c.new_tab);
        b.click(x, y).unwrap();
        assert_eq!(b.tab_count(), 2);
        assert!(b.address.focused);
        b.navigate(PageId::Layout).unwrap();
        let c = b.chrome();
        let (x, y) = center(c.tabs[0].label);
        b.click(x, y).unwrap();
        assert_eq!(b.active_index(), 0);
        assert_eq!(b.page_id(), Some(PageId::Home));
        let c = b.chrome();
        let (x, y) = center(c.tabs[1].close.unwrap());
        b.click(x, y).unwrap();
        assert_eq!(b.tab_count(), 1);
        assert_eq!(b.active_index(), 0);
        let c = b.chrome();
        let (x, y) = center(c.address);
        b.click(x, y).unwrap();
        assert!(b.address.focused && b.address.selected_all);
    }
    #[test]
    fn tab_cap_and_narrow_chrome_no_overlapping_actions() {
        let mut b = browser();
        for _ in 1..MAX_TABS {
            assert!(b.new_tab().unwrap());
        }
        assert!(!b.new_tab().unwrap());
        assert_eq!(b.tab_count(), MAX_TABS);
        assert!(!b.target_enabled(ChromeTarget::NewTab));
        b.resize(
            SurfaceSize {
                width: 480,
                height: 320,
            },
            Dpi::from_scale(1.),
        )
        .unwrap();
        let c = b.chrome();
        for (i, t) in c.tabs.iter().enumerate() {
            let (x, y) = center(t.icon);
            assert_eq!(c.target(x, y), Some(ChromeTarget::Tab(i)));
            if let Some(close) = t.close {
                let (x, y) = center(close);
                assert_eq!(c.target(x, y), Some(ChromeTarget::CloseTab(i)));
            }
        }
        let (x, y) = center(c.new_tab);
        assert_eq!(c.target(x, y), Some(ChromeTarget::NewTab));
        assert!(c.new_tab.x + c.new_tab.width as i32 <= 480);
        assert_eq!(b.active_index(), MAX_TABS - 1);
        b.close_tab(0).unwrap();
        assert_eq!(b.tab_count(), MAX_TABS - 1);
        assert_eq!(b.active_index(), MAX_TABS - 2);
    }
    #[test]
    fn actual_keyboard_focus_skips_disabled_buttons_and_activates_real_targets() {
        let mut b = browser();
        b.focus_address();
        assert_eq!(b.keyboard_focus(), Some(ChromeTarget::Address));
        assert!(b.address.focused);
        b.focus_next(true);
        assert_eq!(b.keyboard_focus(), Some(ChromeTarget::Home));
        assert!(!b.address.focused);
        assert!(b.activate_focus().unwrap());
        assert_eq!(b.page_id(), Some(PageId::Home));
        b.clear_keyboard_focus();
        b.focus_next(false);
        assert_eq!(b.keyboard_focus(), Some(ChromeTarget::Tab(0)));
        b.focus_next(false);
        assert_eq!(b.keyboard_focus(), Some(ChromeTarget::CloseTab(0)));
        b.focus_next(false);
        assert_eq!(b.keyboard_focus(), Some(ChromeTarget::NewTab));
        assert!(b.activate_focus().unwrap());
        assert_eq!(b.tab_count(), 2);
        assert!(b.address.focused);
        let c = b.chrome();
        let (x, y) = center(c.address);
        assert_eq!(b.pointer_move(x, y).1, CursorHint::Text);
        let (x, y) = center(c.back);
        assert_eq!(b.pointer_move(x, y).1, CursorHint::Default);
        let (x, y) = center(c.new_tab);
        assert_eq!(b.pointer_move(x, y).1, CursorHint::Pointer);
        assert_eq!(b.hovered(), Some(ChromeTarget::NewTab));
    }
    #[test]
    fn page_zoom_changes_real_viewport_not_device_chrome_and_retains_hit_alignment() {
        let mut b = browser();
        b.resize(
            SurfaceSize {
                width: 1770,
                height: 1140,
            },
            Dpi::from_scale(1.5),
        )
        .unwrap();
        let chrome = b.chrome();
        let orig = b.geometry();
        b.set_zoom(125).unwrap();
        let zoom = b.geometry();
        assert_eq!(chrome.address, b.chrome().address);
        assert_eq!(orig.content_top, zoom.content_top);
        assert_eq!(orig.dpi, zoom.dpi);
        assert!(
            zoom.viewport.width < orig.viewport.width
                && zoom.viewport.height < orig.viewport.height
        );
        let v = b
            .display()
            .visible(b.scroll())
            .find(|v| {
                matches!(
                    v.command.kind,
                    space_browser::layout::DrawKind::Text { .. }
                        | space_browser::layout::DrawKind::GradientText { .. }
                ) && v.clip.width > 3
                    && v.clip.height > 3
            })
            .unwrap();
        let p = zoom.content_pixels(Rect {
            x: v.clip.x + 1,
            y: v.clip.y + 1,
            width: 1,
            height: 1,
        });
        let (x, y) = zoom.content_point(p.x, p.y).unwrap();
        let expected = b.display().hit_test(b.scroll(), x, y).unwrap().command.node;
        assert_eq!(b.hit_content(p.x, p.y).unwrap().node, expected);
        b.set_zoom(80).unwrap();
        assert!(b.geometry().viewport.width > orig.viewport.width);
        b.set_zoom(100).unwrap();
        assert_eq!(b.geometry().viewport, orig.viewport);
        assert!(b.set_zoom(999).is_err());
        let d = Dpi::from_scale(1.).with_zoom(80);
        for css in 0..400 {
            for px in d.px(css)..d.px(css + 1) {
                assert_eq!(d.hit_css(px), css)
            }
        }
    }
    #[test]
    fn modern_chrome_actually_paints_active_contrast_and_omnibox_focus() {
        let mut b = browser();
        b.open_tab(PageId::Layout).unwrap();
        b.open_tab(PageId::Guide).unwrap();
        b.select_tab(0).unwrap();
        let mut c = Canvas::new(DIM).unwrap();
        let p = Painter::system().unwrap();
        p.paint(&b, &mut c).unwrap();
        let chrome = b.chrome();
        let active = chrome.tabs[0].body;
        let inactive = chrome.tabs[1].body;
        assert_eq!(
            c.pixel(
                (active.x + active.width as i32 / 2) as u32,
                (active.y + active.height as i32 - 2) as u32
            ),
            Some(0xffffff)
        );
        assert_ne!(
            c.pixel(
                (inactive.x + inactive.width as i32 / 2) as u32,
                (inactive.y + inactive.height as i32 - 2) as u32
            ),
            Some(0xffffff)
        );
        let hash = c.digest();
        b.focus_address();
        p.paint(&b, &mut c).unwrap();
        assert_ne!(hash, c.digest());
        assert!(b.address.focused && b.address.selected_all);
    }
}
