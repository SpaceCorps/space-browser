//! Verified same-origin subresources attached to one immutable static snapshot.
//! No automatic agent capability, scripts, imports, external URLs or later refetch.
use crate::static_page::RemoteSnapshot;
use space_browser::{
    css,
    html::{Document, NodeId, NodeKind},
};
use space_browser_network::Resource;
use space_browser_raster::{self as raster, Image};
use space_browser_subresources::{self as sub, GenerationGate, Kind, Payload, Plan};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
const MAX_DECODED_BYTES: usize = 2 * 1024 * 1024;
#[derive(Clone, Debug, Eq, PartialEq)]
struct Sheet {
    nodes: Vec<NodeId>,
    text: Arc<str>,
    final_url: String,
}
#[derive(Clone, Debug, Eq, PartialEq)]
struct Raster {
    nodes: Vec<NodeId>,
    bytes: Arc<[u8]>,
    mime: &'static str,
    final_url: String,
}
#[derive(Clone, Default, Eq, PartialEq)]
pub(crate) struct Assets {
    sheets: Vec<Sheet>,
    images: Vec<Raster>,
    pub planned: usize,
    pub failed: usize,
}
impl std::fmt::Debug for Assets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Assets")
            .field("sheets", &self.sheets.len())
            .field("images", &self.images.len())
            .field("planned", &self.planned)
            .field("failed", &self.failed)
            .finish()
    }
}
impl Assets {
    pub fn from_claimed(plan: &Plan, batch: &sub::Batch) -> Option<Self> {
        if batch.key() != plan.key() || batch.outcomes().len() != plan.entries().len() {
            return None;
        }
        let mut assets = Self {
            planned: plan.entries().len(),
            ..Self::default()
        };
        for (entry, outcome) in plan.entries().iter().zip(batch.outcomes()) {
            if entry.id() != outcome.id {
                return None;
            }
            let Ok(asset) = &outcome.result else {
                assets.failed += 1;
                continue;
            };
            match (&asset.payload, entry.kind()) {
                (Payload::Stylesheet(text), Kind::Stylesheet) => assets.sheets.push(Sheet {
                    nodes: entry.nodes().to_vec(),
                    text: Arc::from(text.as_str()),
                    final_url: asset.final_url().into(),
                }),
                (Payload::Raster(image), Kind::Image) => assets.images.push(Raster {
                    nodes: entry.nodes().to_vec(),
                    bytes: Arc::from(image.bytes()),
                    mime: image.format().mime(),
                    final_url: asset.final_url().into(),
                }),
                _ => return None,
            }
        }
        Some(assets)
    }
    pub fn bytes(&self) -> usize {
        self.sheets
            .iter()
            .map(|s| s.text.len() + s.final_url.len() + s.nodes.len() * 4)
            .sum::<usize>()
            + self
                .images
                .iter()
                .map(|s| s.bytes.len() + s.final_url.len() + s.nodes.len() * 4)
                .sum::<usize>()
    }
    pub fn linked<'a>(&'a self, doc: &Document) -> Vec<css::LinkedStylesheet<'a>> {
        let mut result = Vec::new();
        for sheet in &self.sheets {
            for &node in &sheet.nodes {
                if matches!(doc.node(node).map(|n|&n.kind),Some(NodeKind::Element{name,..}) if name=="link")
                {
                    result.push(css::LinkedStylesheet {
                        node,
                        text: sheet.text.as_ref(),
                    })
                }
            }
        }
        result.sort_by_key(|s| s.node);
        result
    }
    /// Cache policy includes exact ordered linked resource URL identities;
    /// if too long to represent exactly, the caller bypasses the cache.
    pub fn policy(&self) -> String {
        let mut p = "same-origin-static-v1".to_owned();
        let mut refs = Vec::new();
        for sheet in &self.sheets {
            for &node in &sheet.nodes {
                refs.push((node, sheet.final_url.as_str()))
            }
        }
        refs.sort_by_key(|s| s.0);
        for (node, url) in refs {
            use std::fmt::Write;
            let _ = write!(p, "|{}:{}:{}", node.index(), url.len(), url);
        }
        p
    }
    pub fn decode(&self, doc: &Document) -> BTreeMap<NodeId, Arc<Image>> {
        let mut images = BTreeMap::new();
        let mut remaining = MAX_DECODED_BYTES;
        for asset in &self.images {
            if remaining < 4 {
                break;
            }
            let limits = raster::Limits {
                input_bytes: 256 * 1024,
                max_width: 1024,
                max_height: 1024,
                pixels: (remaining / 4) as u64,
                rgba_bytes: remaining,
                working_bytes: 16 * 1024 * 1024,
            };
            let Ok(decoded) = raster::decode_mime(asset.mime, &asset.bytes, limits) else {
                continue;
            };
            let size = decoded.rgba().len();
            if size > remaining {
                continue;
            }
            remaining -= size;
            let decoded = Arc::new(decoded);
            for &node in &asset.nodes {
                if matches!(doc.node(node).map(|n|&n.kind),Some(NodeKind::Element{name,..}) if name=="img")
                {
                    images.insert(node, decoded.clone());
                }
            }
        }
        images
    }
}
pub fn limits() -> sub::Limits {
    sub::Limits {
        entries: 16,
        references: 128,
        url_bytes: 32 * 1024,
        css_bytes: 64 * 1024,
        image_bytes: 256 * 1024,
        total_body_bytes: 512 * 1024,
        concurrency: 3,
        deadline: Duration::from_secs(8),
        per_request: Duration::from_secs(4),
        redirects: 3,
        ..sub::Limits::default()
    }
}
/// The trusted native worker calls only for an explicitly human-initiated
/// navigation. Dropping this future cancels the scoped batch; the outer UI
/// request gate also rejects any stale completion before commit.
pub async fn load_user_navigation(
    address: &str,
    generation: u64,
) -> Result<RemoteSnapshot, String> {
    let response =
        space_browser_network::fetch_user_navigation(address, crate::static_page::fetch_limits())
            .await
            .map_err(|e| e.to_string())?;
    let plan = Plan::from_user_navigation(&response, 1, generation, limits()).ok();
    complete_snapshot(response, plan).await
}
async fn complete_snapshot(
    response: Resource,
    plan: Option<Plan>,
) -> Result<RemoteSnapshot, String> {
    let mut snapshot = RemoteSnapshot::from_resource(response)
        .map_err(|e| format!("Unsupported static page: {e:?}"))?;
    if let Some(plan) = plan {
        let mut gate = GenerationGate::new(plan.key().frame()).map_err(|e| e.to_string())?;
        let lease = gate.begin(&plan).map_err(|e| e.to_string())?;
        let planned = plan.entries().len();
        match sub::fetch_plan(plan.clone(), lease).await {
            Ok(batch) if gate.claim(&batch) => {
                if let Some(assets) = Assets::from_claimed(&plan, &batch) {
                    snapshot.attach_assets(
                        assets,
                        plan.final_document_url(),
                        plan.key().origin().as_str(),
                    );
                }
            }
            _ => snapshot.attach_assets(
                Assets {
                    planned,
                    failed: planned,
                    ..Assets::default()
                },
                plan.final_document_url(),
                plan.key().origin().as_str(),
            ),
        }
    }
    Ok(snapshot)
}
#[cfg(test)]
pub(crate) async fn load_scoped_fixture(
    response: Resource,
    generation: u64,
) -> Result<RemoteSnapshot, String> {
    let plan = Plan::from_loopback_fixture(&response, 1, generation, limits())
        .map_err(|e| e.to_string())?;
    complete_snapshot(response, Some(plan)).await
}
