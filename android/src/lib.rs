//! Bounded Android host bridge; only embedded trusted local documents.
use space_browser::{css, html, layout};
use std::ffi::c_void;

pub const MAX_PACKET: usize = 256 * 1024;
const MAX_COMMANDS: usize = 1024;
const VERSION: u32 = 1;
const MAGIC: u32 = 0x5342_4131;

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
fn local_destination(doc: &html::Document, node: html::NodeId) -> u32 {
    let mut at = Some(node);
    let mut destination = None;
    for _ in 0..doc.nodes().len() {
        let Some(current) = at.and_then(|id| doc.node(id)) else {
            break;
        };
        if let html::NodeKind::Element { name, attributes } = &current.kind {
            if attributes.iter().any(|a| a.name.starts_with("on")) {
                return 0;
            }
            if name == "a" {
                if destination.is_some()
                    || attributes.iter().any(|a| {
                        a.name == "download"
                            || (a.name == "target" && a.value != "_self" && !a.value.is_empty())
                    })
                {
                    return 0;
                }
                destination = attributes
                    .iter()
                    .find(|a| a.name == "href")
                    .and_then(|a| Page::address(&a.value));
                if destination.is_none() {
                    return 0;
                }
            }
        }
        at = current.parent;
    }
    destination.map_or(0, |p| p as u32)
}
fn rgba(color: layout::Color) -> u32 {
    u32::from_be_bytes([color.3, color.0, color.1, color.2])
}
fn word(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_le_bytes());
}

/// Encode actual shared engine paint commands, not HTML or a WebView request.
/// Header: magic, protocol, page, viewport width/height, page height, command count.
/// Command: kind, signed x/y, width/height, ARGB, font size, local destination, UTF-8 length + bytes.
pub fn render(
    page: Page,
    width: u32,
    height: u32,
    measure: &dyn layout::TextMeasure,
) -> Result<Vec<u8>, &'static str> {
    if !(160..=1600).contains(&width) || !(64..=1600).contains(&height) {
        return Err("viewport limit");
    }
    let doc = html::parse(
        page.html(),
        html::Limits {
            max_input_bytes: 32 * 1024,
            max_nodes: 1024,
            max_dom_bytes: 256 * 1024,
            max_depth: 64,
            ..Default::default()
        },
        html::ScanMode::Auto,
    )
    .map_err(|_| "parse")?;
    let style = css::compute(
        &doc,
        &[],
        css::Limits {
            max_source_bytes: 32 * 1024,
            max_styles: 512,
            max_match_work: 500_000,
            ..Default::default()
        },
    )
    .map_err(|_| "style")?;
    let list = layout::layout_with_measurer(
        &doc,
        &style,
        layout::Viewport { width, height },
        layout::Limits {
            max_nodes: 1024,
            max_depth: 64,
            max_draw_items: MAX_COMMANDS,
            max_text_bytes: 64 * 1024,
            max_retained_bytes: MAX_PACKET,
            max_extent: 12_000,
        },
        measure,
    )
    .map_err(|_| "layout")?;
    if list.page_size().height > 12_000 || list.commands().len() > MAX_COMMANDS {
        return Err("page limit");
    }
    let mut out = Vec::new();
    for v in [
        MAGIC,
        VERSION,
        page as u32,
        width,
        height,
        list.page_size().height,
        list.commands().len() as u32,
    ] {
        word(&mut out, v);
    }
    for command in list.commands() {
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
            layout::DrawKind::ImagePlaceholder { alt } => {
                (3, 0xffcbd5e1, 0, list.text(alt).ok_or("image range")?)
            }
        };
        if out.len().saturating_add(36).saturating_add(content.len()) > MAX_PACKET
            || content.len() > 4096
        {
            return Err("packet limit");
        }
        let r = command.rect;
        for v in [
            kind,
            r.x as u32,
            r.y as u32,
            r.width,
            r.height,
            color,
            size,
            local_destination(&doc, command.node),
            content.len() as u32,
        ] {
            word(&mut out, v);
        }
        out.extend_from_slice(content.as_bytes());
    }
    Ok(out)
}

type Measure = unsafe extern "C" fn(*mut c_void, *const u8, usize, u32) -> i32;
struct HostMeasure {
    callback: Measure,
    context: *mut c_void,
}
impl layout::TextMeasure for HostMeasure {
    fn width(&self, text: &str, font_px: u32) -> Result<u32, layout::Error> {
        // SAFETY: bridge supplies synchronous callback and live context; Rust owns `text` for call duration.
        let width = unsafe { (self.callback)(self.context, text.as_ptr(), text.len(), font_px) };
        if !(0..=12000).contains(&width) {
            return Err(layout::Error::Limit("host measure"));
        }
        Ok(width as u32)
    }
}
/// Writes a complete packet or returns zero. No pointer is retained across the call.
///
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
    let Ok(Ok(packet)) = std::panic::catch_unwind(|| {
        render(page, width, height, &HostMeasure { callback, context })
    }) else {
        return 0;
    };
    if packet.len() > capacity {
        return 0;
    }
    // SAFETY: contract requires writable non-overlapping capacity; length checked above.
    unsafe {
        std::ptr::copy_nonoverlapping(packet.as_ptr(), out, packet.len());
    }
    packet.len()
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
        assert_eq!(read(packet, 4), VERSION);
        let mut at = 28;
        let mut commands = Vec::new();
        for _ in 0..read(packet, 24) {
            let len = read(packet, at + 32) as usize;
            commands.push((
                read(packet, at),
                read(packet, at + 28),
                String::from_utf8(packet[at + 36..at + 36 + len].to_vec()).unwrap(),
            ));
            at += 36 + len;
        }
        assert_eq!(at, packet.len());
        commands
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
}
