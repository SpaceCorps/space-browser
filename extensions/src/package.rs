//! Immutable bounded local package snapshot. No CRX, download or unpacking.
use crate::{Error, Manifest};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, Metadata, OpenOptions},
    io::Read,
    path::{Component, Path, PathBuf},
    sync::Arc,
};
const MIB: usize = 1024 * 1024;
#[derive(Clone, Copy, Debug)]
pub struct PackageLimits {
    pub files: usize,
    pub entries: usize,
    pub total_bytes: usize,
    pub file_bytes: usize,
    pub manifest_bytes: usize,
    pub depth: usize,
}
impl Default for PackageLimits {
    fn default() -> Self {
        Self {
            files: 512,
            entries: 1024,
            total_bytes: 16 * MIB,
            file_bytes: 4 * MIB,
            manifest_bytes: 128 * 1024,
            depth: 16,
        }
    }
}
impl PackageLimits {
    fn validate(self) -> Result<Self, Error> {
        if self.files == 0
            || self.files > 2048
            || self.entries == 0
            || self.entries > 4096
            || self.total_bytes == 0
            || self.total_bytes > 64 * MIB
            || self.file_bytes == 0
            || self.file_bytes > 16 * MIB
            || self.manifest_bytes == 0
            || self.manifest_bytes > 512 * 1024
            || self.depth == 0
            || self.depth > 32
        {
            return Err(Error::Limit("package limits"));
        }
        Ok(self)
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ExtensionId(String);
impl ExtensionId {
    pub fn parse(s: &str) -> Result<Self, Error> {
        if s.len() != 32 || !s.bytes().all(|b| (b'a'..=b'p').contains(&b)) {
            return Err(Error::InvalidId);
        }
        Ok(Self(s.to_owned()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn origin(&self) -> String {
        format!("chrome-extension://{}", self.0)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdentityKind {
    LocalRootDerived,
    DeclaredKeyUnverified,
}
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct PackageDigest([u8; 32]);
impl PackageDigest {
    pub fn hex(self) -> String {
        use std::fmt::Write;
        let mut s = String::with_capacity(64);
        for b in self.0 {
            let _ = write!(s, "{b:02x}");
        }
        s
    }
}
impl std::fmt::Debug for PackageDigest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.hex())
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct PackagePath(String);
impl PackagePath {
    pub fn parse(s: &str) -> Result<Self, Error> {
        if s.is_empty() || s.len() > 240 || !s.is_ascii() {
            return Err(Error::UnsafePath);
        }
        for component in s.split('/') {
            if component.is_empty()
                || component.starts_with('.')
                || component.ends_with('.')
                || !component
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
            {
                return Err(Error::UnsafePath);
            }
            let stem = component
                .split('.')
                .next()
                .unwrap_or("")
                .to_ascii_uppercase();
            if matches!(
                stem.as_str(),
                "CON"
                    | "PRN"
                    | "AUX"
                    | "NUL"
                    | "COM1"
                    | "COM2"
                    | "COM3"
                    | "COM4"
                    | "COM5"
                    | "COM6"
                    | "COM7"
                    | "COM8"
                    | "COM9"
                    | "LPT1"
                    | "LPT2"
                    | "LPT3"
                    | "LPT4"
                    | "LPT5"
                    | "LPT6"
                    | "LPT7"
                    | "LPT8"
                    | "LPT9"
            ) {
                return Err(Error::UnsafePath);
            }
        }
        Ok(Self(s.to_owned()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
fn hash(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}
fn extension_id(bytes: &[u8]) -> ExtensionId {
    let digest = hash(bytes);
    let mut s = String::with_capacity(32);
    for b in &digest[..16] {
        s.push((b'a' + (b >> 4)) as char);
        s.push((b'a' + (b & 15)) as char);
    }
    ExtensionId(s)
}
fn der_item(input: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    if input.first().copied() != Some(tag) {
        return None;
    }
    let first = *input.get(1)?;
    let (n, offset) = if first & 0x80 == 0 {
        (usize::from(first), 2)
    } else {
        let count = (first & 0x7f) as usize;
        if count == 0 || count > 4 || input.get(2) == Some(&0) {
            return None;
        }
        let mut n = 0usize;
        for b in input.get(2..2 + count)? {
            n = n.checked_mul(256)?.checked_add(usize::from(*b))?
        }
        if n < 128 {
            return None;
        }
        (n, 2 + count)
    };
    let end = offset.checked_add(n)?;
    Some((input.get(offset..end)?, input.get(end..)?))
}
fn declared_id(key: &str) -> Result<ExtensionId, Error> {
    if key.len() > 8192 || key.bytes().any(|b| b.is_ascii_whitespace()) {
        return Err(Error::InvalidManifest("key"));
    }
    let b = STANDARD
        .decode(key.as_bytes())
        .map_err(|_| Error::InvalidManifest("key"))?;
    // Require a definite-length SPKI-shaped DER envelope. This is not a
    // signature or proof of ownership; an attacker can declare a public key.
    let (outer, tail) = der_item(&b, 0x30).ok_or(Error::InvalidManifest("key"))?;
    let (algorithm, rest) = der_item(outer, 0x30).ok_or(Error::InvalidManifest("key"))?;
    let (bits, remaining) = der_item(rest, 0x03).ok_or(Error::InvalidManifest("key"))?;
    if !tail.is_empty()
        || !remaining.is_empty()
        || algorithm.is_empty()
        || bits.len() < 17
        || bits.first() != Some(&0)
    {
        return Err(Error::InvalidManifest("key"));
    }
    Ok(extension_id(&b))
}
fn is_link(meta: &Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}
fn real_metadata(path: &Path) -> Result<Metadata, Error> {
    let m = fs::symlink_metadata(path).map_err(|_| Error::Io)?;
    if is_link(&m) {
        return Err(Error::UnsafePath);
    }
    Ok(m)
}
fn absolute_root(input: &Path) -> Result<PathBuf, Error> {
    if input
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(Error::UnsafePath);
    }
    let absolute = std::path::absolute(input).map_err(|_| Error::Io)?;
    for p in absolute.ancestors() {
        if p.as_os_str().is_empty() {
            continue;
        }
        if !real_metadata(p)?.is_dir() {
            return Err(Error::UnsafePath);
        }
    }
    let root = absolute.canonicalize().map_err(|_| Error::Io)?;
    if !real_metadata(&root)?.is_dir() {
        return Err(Error::UnsafePath);
    }
    Ok(root)
}
fn contained(root: &Path, path: &Path) -> Result<(), Error> {
    if !path
        .canonicalize()
        .map_err(|_| Error::Io)?
        .starts_with(root)
    {
        return Err(Error::UnsafePath);
    }
    let mut p = path;
    loop {
        real_metadata(p)?;
        if p == root {
            break;
        }
        p = p.parent().ok_or(Error::UnsafePath)?;
    }
    Ok(())
}
fn snapshot_file(root: &Path, path: &Path, cap: usize) -> Result<Vec<u8>, Error> {
    contained(root, path)?;
    let mut o = OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.custom_flags(0x00200000);
    }
    let f = o.open(path).map_err(|_| Error::Io)?;
    let meta = f.metadata().map_err(|_| Error::Io)?;
    if is_link(&meta) || !meta.is_file() {
        return Err(Error::UnsafePath);
    }
    if meta.len() > cap as u64 {
        return Err(Error::Limit("file bytes"));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    f.take(cap as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Io)?;
    if bytes.len() > cap {
        return Err(Error::Limit("file bytes"));
    }
    contained(root, path)?;
    Ok(bytes)
}
#[derive(Clone)]
pub struct Package {
    pub(crate) id: ExtensionId,
    pub(crate) source: [u8; 32],
    pub(crate) digest: PackageDigest,
    identity: IdentityKind,
    manifest: Manifest,
    files: BTreeMap<PackagePath, Arc<[u8]>>,
    pub(crate) total: usize,
}
impl Package {
    pub fn id(&self) -> &ExtensionId {
        &self.id
    }
    pub fn digest(&self) -> PackageDigest {
        self.digest
    }
    pub fn identity_kind(&self) -> IdentityKind {
        self.identity
    }
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }
    pub fn total_bytes(&self) -> usize {
        self.total
    }
    pub fn file_count(&self) -> usize {
        self.files.len()
    }
    /// Only a declared, approved package path. Bytes are the immutable preview
    /// snapshot, never a later ambient filesystem read or arbitrary script.
    pub fn file(&self, path: &PackagePath) -> Option<&[u8]> {
        if !self.manifest.declared_files.contains(path) {
            return None;
        }
        self.files.get(path).map(|p| p.as_ref())
    }
}
impl std::fmt::Debug for Package {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Package")
            .field("id", &self.id)
            .field("digest", &self.digest)
            .field("identity", &self.identity)
            .field("file_count", &self.files.len())
            .field("total", &self.total)
            .finish_non_exhaustive()
    }
}
#[derive(Debug)]
pub struct InstallPreview {
    pub(crate) package: Package,
}
impl InstallPreview {
    pub fn package(&self) -> &Package {
        &self.package
    }
    pub fn id(&self) -> &ExtensionId {
        self.package.id()
    }
    pub fn digest(&self) -> PackageDigest {
        self.package.digest()
    }
    pub fn manifest(&self) -> &Manifest {
        self.package.manifest()
    }
}
/// The trusted operator selects an unpacked local folder. Every path is
/// bounded and canonical within a real root, no symlink/reparse traversal.
/// Snapshot all package bytes once; later approval uses this exact digest.
pub fn preview_package(
    root: impl AsRef<Path>,
    limits: PackageLimits,
) -> Result<InstallPreview, Error> {
    let limits = limits.validate()?;
    let root = absolute_root(root.as_ref())?;
    #[cfg(windows)]
    let source = hash(root.to_string_lossy().to_lowercase().as_bytes());
    #[cfg(not(windows))]
    let source = hash(root.as_os_str().as_encoded_bytes());
    let mut files = BTreeMap::new();
    let mut seen = BTreeSet::<String>::new();
    let mut stack = vec![(root.clone(), String::new(), 0usize)];
    let mut total = 0usize;
    let mut count = 0usize;
    while let Some((dir, prefix, depth)) = stack.pop() {
        contained(&root, &dir)?;
        if depth > limits.depth {
            return Err(Error::Limit("package depth"));
        }
        let children = fs::read_dir(&dir).map_err(|_| Error::Io)?;
        for child in children {
            let child = child.map_err(|_| Error::Io)?;
            count += 1;
            if count > limits.entries {
                return Err(Error::Limit("package entries"));
            }
            let name = child.file_name();
            let name = name.to_str().ok_or(Error::UnsafePath)?;
            if [".pem", ".key", ".pfx", ".p12"]
                .iter()
                .any(|suffix| name.to_ascii_lowercase().ends_with(suffix))
            {
                return Err(Error::UnsafePath);
            }
            let relative = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            let rel = PackagePath::parse(&relative)?;
            if !seen.insert(relative.to_ascii_lowercase()) {
                return Err(Error::UnsafePath);
            }
            let path = child.path();
            let meta = real_metadata(&path)?;
            if name.eq_ignore_ascii_case("manifest.json") && relative != "manifest.json" {
                return Err(Error::DuplicateManifest);
            }
            if meta.is_dir() {
                stack.push((path, relative, depth + 1));
                continue;
            }
            if !meta.is_file() {
                return Err(Error::UnsafePath);
            }
            if files.len() >= limits.files {
                return Err(Error::Limit("package files"));
            }
            let cap = limits
                .file_bytes
                .min(limits.total_bytes.saturating_sub(total))
                .min(if relative == "manifest.json" {
                    limits.manifest_bytes
                } else {
                    limits.file_bytes
                });
            let bytes = snapshot_file(&root, &path, cap)?;
            total = total
                .checked_add(bytes.len())
                .filter(|n| *n <= limits.total_bytes)
                .ok_or(Error::Limit("package bytes"))?;
            files.insert(rel, Arc::<[u8]>::from(bytes));
        }
    }
    let manifest_path = PackagePath::parse("manifest.json")?;
    let raw = files
        .get(&manifest_path)
        .ok_or(Error::InvalidManifest("manifest.json missing"))?;
    let manifest = crate::manifest::parse_manifest(raw)?;
    for path in &manifest.declared_files {
        let data = files.get(path).ok_or(Error::MissingFile)?;
        let lower = path.as_str().to_ascii_lowercase();
        if [".js", ".mjs", ".css", ".html", ".htm"]
            .iter()
            .any(|suffix| lower.ends_with(suffix))
            && std::str::from_utf8(data).is_err()
        {
            return Err(Error::InvalidManifest("declared text encoding"));
        }
    }
    let (id, identity) = match manifest.declared_key.as_deref() {
        Some(k) => (declared_id(k)?, IdentityKind::DeclaredKeyUnverified),
        None => {
            let mut b = Vec::from(b"space-browser-unpacked-root-v1\0".as_slice());
            b.extend_from_slice(&source);
            (extension_id(&b), IdentityKind::LocalRootDerived)
        }
    };
    let mut digest = Sha256::new();
    digest.update(b"space-browser-unpacked-package-v1\0");
    for (path, data) in &files {
        digest.update((path.as_str().len() as u32).to_le_bytes());
        digest.update(path.as_str().as_bytes());
        digest.update((data.len() as u64).to_le_bytes());
        digest.update(data.as_ref());
    }
    let digest = PackageDigest(digest.finalize().into());
    Ok(InstallPreview {
        package: Package {
            id,
            source,
            digest,
            identity,
            manifest,
            files,
            total,
        },
    })
}
