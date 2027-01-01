//! Separate fixed, bundled interactive fixture. No caller-supplied HTML or JS over IPC.
//! The broker's native document and display list are authoritative; worker edits are proposals.
use crate::{
    broker::{Cancellation, Error, Policy, Renderer},
    protocol::*,
};
use space_browser::{
    css,
    html::{self, Document, NodeId, NodeKind, ScanMode, dom::FixtureTextEdit},
    layout::{self, DisplayList, Scroll, Viewport},
};
use space_browser_js::{DocumentKey, InteractiveFixture, Limits};
use std::{
    io::{self, Read, Write},
    path::Path,
    time::{Duration, Instant},
};

const HTML: &str = "<main><p id='count'>Count 0</p><button id='increment'>Increment</button><button id='fail'>Fail test</button></main>";
const SCRIPT: &str = "
let count=0;
document.getElementById('increment').addEventListener('click', event => {
    if (event.isTrusted) throw new Error('unexpected trusted input');
    document.getElementById('count').textContent='Count '+(++count);
});
document.getElementById('fail').addEventListener('click', () => {
    document.getElementById('count').textContent='not committed';
    throw new Error('fixture intentional failure');
});";
const EVENT_DEADLINE: Duration = Duration::from_secs(1);

fn document() -> Result<Document, Error> {
    html::parse(
        HTML.as_bytes(),
        html::Limits {
            max_input_bytes: MAX_HTML,
            max_nodes: 1024,
            max_depth: 64,
            max_dom_bytes: 256 * 1024,
            ..Default::default()
        },
        ScanMode::Auto,
    )
    .map_err(|_| Error::InvalidFixture)
}
fn paint(doc: &Document, viewport: Viewport) -> Result<DisplayList, Error> {
    if viewport.width > 2048 || viewport.height > 2048 {
        return Err(Error::InvalidFixture);
    }
    let styles = css::compute(doc, &[], css::Limits::default()).map_err(|_| Error::Protocol)?;
    layout::layout(
        doc,
        &styles,
        viewport,
        layout::Limits {
            max_nodes: 1024,
            max_depth: 64,
            max_draw_items: 8192,
            max_text_bytes: 128 * 1024,
            max_retained_bytes: 2 * 1024 * 1024,
            max_extent: 32 * 1024,
        },
    )
    .map_err(|_| Error::Protocol)
}
fn button_at(doc: &Document, list: &DisplayList, scroll: Scroll, x: i32, y: i32) -> Option<NodeId> {
    let n = list.hit_test(scroll, x, y)?.command.node;
    let node = doc.node(n)?;
    let candidate = match &node.kind {
        NodeKind::Text(_) => node.parent?,
        _ => n,
    };
    match &doc.node(candidate)?.kind {
        NodeKind::Element { name, attributes }
            if name == "button"
                && attributes.iter().any(|a| {
                    a.name == "id" && matches!(a.value.as_str(), "increment" | "fail")
                }) =>
        {
            Some(candidate)
        }
        _ => None,
    }
}
fn patch(
    doc: &Document,
    edits: Vec<TextEdit>,
    viewport: Viewport,
) -> Result<(Document, DisplayList), Error> {
    if edits.len() > 64 || protocol_receipt_size(&edits)? > MAX_RECEIPT {
        return Err(Error::Protocol);
    }
    let mut native = Vec::with_capacity(edits.len());
    for edit in edits {
        native.push(FixtureTextEdit {
            node: NodeId::from_index(edit.node).ok_or(Error::Protocol)?,
            expected: edit.expected,
            replacement: edit.replacement,
        });
    }
    let mut candidate = doc.clone();
    candidate
        .apply_fixture_text_edits(&native)
        .map_err(|_| Error::Protocol)?;
    let list = paint(&candidate, viewport)?;
    Ok((candidate, list))
}
fn protocol_receipt_size(edits: &[TextEdit]) -> Result<usize, Error> {
    // Includes JSON escaping, in addition to the native DOM's independent aggregate UTF-8 caps.
    frame(&edits)
        .map(|bytes| bytes.len())
        .map_err(|_| Error::Protocol)
}

/// Opaque host-only identity of one painted fixture view. Capture at the actual paint,
/// retain with the original input, and never reconstruct from a revision or a new view.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct PaintStamp {
    identity: (u64, u64, u64),
    revision: u64,
    scroll: Scroll,
}

/// Host-owned fixed fixture session, not a general navigation or browser activation API.
/// Only matching press/release hits against the current authoritative display list may dispatch.
pub struct InteractiveRenderer {
    worker: Renderer,
    document: Document,
    list: DisplayList,
    revision: u64,
}
impl InteractiveRenderer {
    pub fn spawn(
        path: &Path,
        frame: u64,
        navigation: u64,
        policy: Policy,
        viewport: Viewport,
    ) -> Result<Self, Error> {
        if policy != Policy::TrustedLocalFixture {
            return Err(Error::UnsupportedSandbox);
        }
        let document = document()?;
        let list = paint(&document, viewport)?;
        let worker = Renderer::spawn_interactive(path, frame, navigation, policy)?;
        Ok(Self {
            worker,
            document,
            list,
            revision: 0,
        })
    }
    pub fn document(&self) -> &Document {
        &self.document
    }
    pub fn display_list(&self) -> &DisplayList {
        &self.list
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn paint_stamp(&self, scroll: Scroll) -> PaintStamp {
        PaintStamp {
            identity: self.worker.paint_identity(),
            revision: self.revision,
            scroll: self.list.clamp_scroll(scroll),
        }
    }
    pub fn pid(&self) -> Option<u32> {
        self.worker.pid()
    }
    pub fn cancellation(&self) -> Cancellation {
        self.worker.cancellation()
    }
    /// Both positions must hit the same current painted fixture button. Retain the stamp
    /// from the original painted view for the input; never obtain a replacement stamp on delivery.
    /// Stale frame/navigation/session/revision is fatal. Input has no trusted/default action.
    pub fn click(
        &mut self,
        stamp: PaintStamp,
        press: (i32, i32),
        release: (i32, i32),
    ) -> Result<bool, Error> {
        if self.worker.pid().is_none() {
            return Err(Error::Closed);
        }
        let stale =
            stamp.identity != self.worker.paint_identity() || stamp.revision != self.revision;
        if stale || self.worker.cancellation().cancelled() {
            self.worker.terminate();
            return Err(if stale {
                Error::Protocol
            } else {
                Error::Cancelled
            });
        }
        let scroll = stamp.scroll;
        let revision = stamp.revision;
        let Some(target) =
            button_at(&self.document, &self.list, scroll, press.0, press.1).filter(|target| {
                Some(*target) == button_at(&self.document, &self.list, scroll, release.0, release.1)
            })
        else {
            return Ok(false);
        };
        if self.revision >= INTERACTIVE_TURNS {
            self.worker.terminate();
            return Err(Error::TurnQuota);
        }
        let start = Instant::now();
        let result = (|| {
            let answer = self.worker.exchange(
                Command::FixtureClick {
                    revision,
                    node: target.index(),
                },
                EVENT_DEADLINE,
            )?;
            let edits = match answer {
                Answer::TextReceipt {
                    revision: received,
                    edits,
                } if received == revision + 1 => edits,
                Answer::Failed { fault } => return Err(Error::Remote(fault)),
                _ => return Err(Error::Protocol),
            };
            let (document, list) = patch(&self.document, edits, self.list.viewport())?;
            if self.worker.cancellation().cancelled() {
                return Err(Error::Cancelled);
            }
            if start.elapsed() >= EVENT_DEADLINE {
                return Err(Error::Timeout);
            }
            self.document = document;
            self.list = list;
            self.revision += 1;
            Ok(true)
        })();
        if result.is_err() {
            self.worker.terminate();
        }
        result
    }
    pub fn close(self) -> Result<(), Error> {
        self.worker.close()
    }
}

pub(crate) fn serve_interactive(
    mut input: impl Read,
    mut output: impl Write,
    token: Token,
    key: DocumentKey,
    diagnostics: Ready,
) -> io::Result<()> {
    let fail = |_| io::Error::other("interactive fixture initialization refused");
    let original = document().map_err(fail)?;
    let mut realm = InteractiveFixture::new(
        key.clone(),
        original.clone(),
        Limits {
            turn: Duration::from_millis(100),
            source_bytes: 32 * 1024,
            ..Default::default()
        },
    )
    .map_err(|_| io::Error::other("fixture realm refused"))?;
    realm
        .evaluate(&key, SCRIPT)
        .map_err(|_| io::Error::other("fixture script refused"))?;
    if *realm.document() != original {
        return Err(io::Error::other("startup document changed"));
    }
    write_frame(
        &mut output,
        &Response {
            version: VERSION,
            token: token.clone(),
            seq: 1,
            answer: Answer::InteractiveReady { diagnostics },
        },
    )?;
    let mut revision = 0u64;
    let mut expected = 2u64;
    while let Some(req) = read_frame::<Request>(&mut input)? {
        if req.version != VERSION || req.token != token || req.seq != expected {
            return Err(io::Error::other("interactive identity/sequence refused"));
        }
        expected += 1;
        let (answer, exit) = match req.command {
            Command::Stop {} => (Answer::Closed {}, true),
            Command::FixtureClick { revision: r, node }
                if r == revision && r < INTERACTIVE_TURNS =>
            {
                let before = realm.document().clone();
                let target =
                    NodeId::from_index(node).ok_or_else(|| io::Error::other("invalid target"))?;
                if !matches!(before.node(target).map(|n| &n.kind), Some(NodeKind::Element { name, attributes })
                    if name == "button" && attributes.iter().any(|a| a.name == "id" && matches!(a.value.as_str(), "increment" | "fail")))
                {
                    return Err(io::Error::other("target not bundled button"));
                }
                match realm.dispatch_click(&key, target) {
                    Err(e) => (Answer::Failed { fault: e.into() }, true),
                    Ok(_) => {
                        let after = realm.document();
                        if before.nodes().len() != after.nodes().len() {
                            return Err(io::Error::other("fixture structure changed"));
                        }
                        let mut edits = Vec::new();
                        for (i, (old, new)) in before.nodes().iter().zip(after.nodes()).enumerate()
                        {
                            if old == new {
                                continue;
                            }
                            let (NodeKind::Text(expected), NodeKind::Text(replacement)) =
                                (&old.kind, &new.kind)
                            else {
                                return Err(io::Error::other("unexpected edit"));
                            };
                            edits.push(TextEdit {
                                node: i as u32,
                                expected: expected.clone(),
                                replacement: replacement.clone(),
                            });
                        }
                        if edits.len() > 64
                            || protocol_receipt_size(&edits).map_or(true, |n| n > MAX_RECEIPT)
                        {
                            return Err(io::Error::other("receipt cap"));
                        }
                        revision += 1;
                        (Answer::TextReceipt { revision, edits }, false)
                    }
                }
            }
            _ => return Err(io::Error::other("interactive command refused")),
        };
        write_frame(
            &mut output,
            &Response {
                version: VERSION,
                token: token.clone(),
                seq: req.seq,
                answer,
            },
        )?;
        if exit {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_refuses_forged_and_stale_receipts_without_mutating_current_document() {
        let doc = document().unwrap();
        let original = doc.clone();
        let vp = Viewport {
            width: 640,
            height: 480,
        };
        let index = doc
            .nodes()
            .iter()
            .position(|node| matches!(&node.kind, NodeKind::Text(s) if s=="Count 0"))
            .unwrap() as u32;
        let good = TextEdit {
            node: index,
            expected: "Count 0".into(),
            replacement: "Count 1".into(),
        };
        let stale = TextEdit {
            expected: "Count 9".into(),
            ..good.clone()
        };
        let forged = TextEdit {
            node: u32::MAX,
            ..good.clone()
        };
        assert!(patch(&doc, vec![stale], vp).is_err());
        assert!(patch(&doc, vec![good.clone(), forged], vp).is_err());
        assert!(patch(&doc, vec![good.clone(), good.clone()], vp).is_err());
        assert!(
            patch(
                &doc,
                vec![good.clone()],
                Viewport {
                    width: 0,
                    height: 0
                }
            )
            .is_err()
        );
        assert_eq!(doc, original);
        let (candidate, _) = patch(&doc, vec![good], vp).unwrap();
        assert_ne!(candidate, doc);
        assert_eq!(doc, original);
    }
}
