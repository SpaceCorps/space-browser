#![deny(unsafe_op_in_unsafe_fn)]
use reqwest::{Client, redirect::Policy};
use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::time::Duration;
use url::Url;

const API: &str = "https://api.github.com/repos/SpaceCorps/space-browser/releases?per_page=20";
const REPO: &str = "https://github.com/SpaceCorps/space-browser";
const API_MAX: usize = 512 * 1024;
const MANIFEST_MAX: usize = 16 * 1024;
pub const SETUP_MAX: usize = 32 * 1024 * 1024;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    Stable,
    DeveloperPreview,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Asset {
    pub id: u64,
    pub name: String,
    pub size: usize,
    pub sha256: [u8; 32],
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Release {
    pub id: u64,
    pub tag: String,
    pub version: Version,
    pub preview: bool,
    pub setup: Asset,
    pub manifest: Asset,
}
impl Release {
    pub fn validate(&self, current: &Version, channel: Channel) -> Result<()> {
        if parse_tag(&self.tag)? != self.version
            || self.version <= *current
            || (channel == Channel::Stable && self.preview)
            || self.id == 0
            || self.setup.id == 0
            || self.manifest.id == 0
            || self.setup.id == self.manifest.id
            || self.setup.name != format!("space-browser-{}-windows-x64-setup.exe", self.tag)
            || self.manifest.name != "SHA256SUMS"
            || self.setup.size == 0
            || self.setup.size > SETUP_MAX
            || self.manifest.size == 0
            || self.manifest.size > MANIFEST_MAX
        {
            return Err(Error::Policy);
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Network,
    Policy,
    Bounds,
    Manifest,
    Integrity,
    Signature,
    Trust(i32),
    Publisher,
    Timestamp,
    Metadata,
    Install,
    Io,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Update refused: {self:?}")
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;
pub fn digest(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}
pub fn parse_digest(hex: &str) -> Result<[u8; 32]> {
    if hex.len() != 64
        || !hex
            .as_bytes()
            .iter()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
    {
        return Err(Error::Integrity);
    }
    let mut a = [0u8; 32];
    for (i, p) in hex.as_bytes().chunks_exact(2).enumerate() {
        a[i] = u8::from_str_radix(std::str::from_utf8(p).map_err(|_| Error::Integrity)?, 16)
            .map_err(|_| Error::Integrity)?;
    }
    Ok(a)
}
pub fn parse_tag(tag: &str) -> Result<Version> {
    let v =
        Version::parse(tag.strip_prefix('v').ok_or(Error::Policy)?).map_err(|_| Error::Policy)?;
    // Preview status is explicit GitHub release metadata; Windows version resources are numeric.
    if !v.pre.is_empty()
        || !v.build.is_empty()
        || v.major > 65535
        || v.minor > 65535
        || v.patch > 65535
        || format!("v{v}") != tag
    {
        return Err(Error::Policy);
    }
    Ok(v)
}
fn asset(v: &Value, tag: &str, name: &str, cap: usize) -> Result<Asset> {
    let id = v
        .get("id")
        .and_then(Value::as_u64)
        .filter(|x| *x > 0)
        .ok_or(Error::Policy)?;
    let size = v
        .get("size")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n > 0 && *n <= cap)
        .ok_or(Error::Bounds)?;
    if v.get("name").and_then(Value::as_str) != Some(name)
        || v.get("state").and_then(Value::as_str) != Some("uploaded")
        || v.get("browser_download_url").and_then(Value::as_str)
            != Some(&format!("{REPO}/releases/download/{tag}/{name}"))
    {
        return Err(Error::Policy);
    }
    let sha256 = parse_digest(
        v.get("digest")
            .and_then(Value::as_str)
            .and_then(|s| s.strip_prefix("sha256:"))
            .ok_or(Error::Integrity)?,
    )?;
    Ok(Asset {
        id,
        name: name.into(),
        size,
        sha256,
    })
}
pub fn choose_release(
    body: &[u8],
    current: &Version,
    channel: Channel,
    skip: Option<&Version>,
) -> Result<Option<Release>> {
    if body.len() > API_MAX {
        return Err(Error::Bounds);
    }
    let json: Value = serde_json::from_slice(body).map_err(|_| Error::Policy)?;
    let arr = json.as_array().ok_or(Error::Policy)?;
    if arr.len() > 20 {
        return Err(Error::Bounds);
    }
    let mut best: Option<Release> = None;
    let mut seen = std::collections::BTreeSet::new();
    for r in arr {
        let tag = r
            .get("tag_name")
            .and_then(Value::as_str)
            .ok_or(Error::Policy)?;
        let Ok(version) = parse_tag(tag) else {
            continue;
        };
        if version <= *current {
            continue;
        }
        let preview = r
            .get("prerelease")
            .and_then(Value::as_bool)
            .ok_or(Error::Policy)?;
        if r.get("draft").and_then(Value::as_bool) != Some(false)
            || channel == Channel::Stable && preview
        {
            continue;
        }
        if !seen.insert(version.clone()) {
            return Err(Error::Policy);
        }
        let id = r
            .get("id")
            .and_then(Value::as_u64)
            .filter(|i| *i > 0)
            .ok_or(Error::Policy)?;
        let assets = r
            .get("assets")
            .and_then(Value::as_array)
            .ok_or(Error::Policy)?;
        if assets.len() > 32 {
            return Err(Error::Bounds);
        }
        let setup_name = format!("space-browser-{tag}-windows-x64-setup.exe");
        let get = |name: &str, cap| -> Result<Asset> {
            let mut iter = assets
                .iter()
                .filter(|a| a.get("name").and_then(Value::as_str) == Some(name));
            let a = asset(iter.next().ok_or(Error::Policy)?, tag, name, cap)?;
            if iter.next().is_some() {
                return Err(Error::Policy);
            }
            Ok(a)
        };
        let release = Release {
            id,
            tag: tag.into(),
            version,
            preview,
            setup: get(&setup_name, SETUP_MAX)?,
            manifest: get("SHA256SUMS", MANIFEST_MAX)?,
        };
        if best.as_ref().is_none_or(|b| release.version > b.version) {
            best = Some(release)
        }
    }
    Ok(best.filter(|r| !skip.is_some_and(|s| r.version <= *s)))
}
pub fn check_manifest(data: &[u8], rel: &Release) -> Result<()> {
    if data.len() != rel.manifest.size
        || data.len() > MANIFEST_MAX
        || digest(data) != rel.manifest.sha256
    {
        return Err(Error::Integrity);
    }
    let s = std::str::from_utf8(data).map_err(|_| Error::Manifest)?;
    let mut lines = std::collections::BTreeMap::new();
    for line in s.lines() {
        let (hash, n) = line.split_once("  ").ok_or(Error::Manifest)?;
        if n.is_empty()
            || n.contains('/')
            || n.contains('\\')
            || n.contains(':')
            || lines.insert(n, parse_digest(hash)?).is_some()
        {
            return Err(Error::Manifest);
        }
    }
    let portable = format!("space-browser-{}-windows-x64.zip", rel.tag);
    if lines.len() != 2
        || !lines.contains_key(portable.as_str())
        || lines.get(rel.setup.name.as_str()) != Some(&rel.setup.sha256)
    {
        return Err(Error::Manifest);
    }
    Ok(())
}
fn redirect_allowed(u: &Url) -> bool {
    u.scheme() == "https"
        && u.port_or_known_default() == Some(443)
        && u.username().is_empty()
        && u.password().is_none()
        && u.fragment().is_none()
        && matches!(
            u.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}
pub struct GitHub {
    api: Client,
    download: Client,
}
impl GitHub {
    pub fn new() -> Result<Self> {
        let client = |redirect| {
            Client::builder()
                .user_agent("SpaceBrowserUpdater/1")
                .https_only(true)
                .no_proxy()
                .redirect(redirect)
                .connect_timeout(Duration::from_secs(8))
                .timeout(Duration::from_secs(30))
                .build()
                .map_err(|_| Error::Network)
        };
        Ok(Self {
            api: client(Policy::none())?,
            download: client(Policy::custom(|a| {
                if a.previous().len() >= 3
                    || !redirect_allowed(a.url())
                    || a.url().host_str() == Some("github.com")
                {
                    a.stop()
                } else {
                    a.follow()
                }
            }))?,
        })
    }
    async fn bounded(client: &Client, url: &str, cap: usize) -> Result<Vec<u8>> {
        let mut response = client
            .get(url)
            .header(
                "Accept",
                "application/octet-stream, application/vnd.github+json",
            )
            .send()
            .await
            .map_err(|_| Error::Network)?;
        if !response.status().is_success()
            || response.content_length().is_some_and(|n| n > cap as u64)
        {
            return Err(Error::Network);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Error::Network)? {
            if chunk.len() > cap - body.len() {
                return Err(Error::Bounds);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
    pub async fn check(
        &self,
        current: &Version,
        channel: Channel,
        skip: Option<&Version>,
    ) -> Result<Option<Release>> {
        let body = Self::bounded(&self.api, API, API_MAX).await?;
        choose_release(&body, current, channel, skip)
    }
    async fn fetch(&self, rel: &Release, asset: &Asset) -> Result<Vec<u8>> {
        let url = format!("{REPO}/releases/download/{}/{}", rel.tag, asset.name);
        let body = Self::bounded(&self.download, &url, asset.size).await?;
        if body.len() != asset.size || digest(&body) != asset.sha256 {
            return Err(Error::Integrity);
        }
        Ok(body)
    }
    pub async fn download_verified_bytes(
        &self,
        rel: &Release,
        current: &Version,
        channel: Channel,
    ) -> Result<Vec<u8>> {
        rel.validate(current, channel)?;
        check_manifest(&self.fetch(rel, &rel.manifest).await?, rel)?;
        let setup = self.fetch(rel, &rel.setup).await?;
        // Re-read official release metadata to reject a mutated, replaced or stale release between lookup and download.
        if self.check(current, channel, None).await?.as_ref() != Some(rel) {
            return Err(Error::Policy);
        }
        Ok(setup)
    }
}
pub mod pe_resource;
#[cfg(test)]
mod tests;
#[cfg(windows)]
pub mod windows;
