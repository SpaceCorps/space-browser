//! Strict MV3 subset, parsed declarations only; no extension JS execution.
use crate::{Error, HostPattern, PackagePath};
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use std::{collections::BTreeSet, fmt};
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum Permission {
    Storage,
    ActiveTab,
    Scripting,
    Tabs,
    Alarms,
    ContextMenus,
    Notifications,
    Bookmarks,
    History,
    Cookies,
    Downloads,
    WebRequest,
    DeclarativeNetRequest,
    NativeMessaging,
    Debugger,
    Management,
    ClipboardRead,
    ClipboardWrite,
    UnlimitedStorage,
    Offscreen,
    SidePanel,
    Unsupported(String),
}
impl Permission {
    pub fn parse(s: &str) -> Result<Self, Error> {
        if s.is_empty()
            || s.len() > 80
            || !s
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
        {
            return Err(Error::InvalidManifest("permission"));
        }
        Ok(match s {
            "storage" => Self::Storage,
            "activeTab" => Self::ActiveTab,
            "scripting" => Self::Scripting,
            "tabs" => Self::Tabs,
            "alarms" => Self::Alarms,
            "contextMenus" => Self::ContextMenus,
            "notifications" => Self::Notifications,
            "bookmarks" => Self::Bookmarks,
            "history" => Self::History,
            "cookies" => Self::Cookies,
            "downloads" => Self::Downloads,
            "webRequest" => Self::WebRequest,
            "declarativeNetRequest" => Self::DeclarativeNetRequest,
            "nativeMessaging" => Self::NativeMessaging,
            "debugger" => Self::Debugger,
            "management" => Self::Management,
            "clipboardRead" => Self::ClipboardRead,
            "clipboardWrite" => Self::ClipboardWrite,
            "unlimitedStorage" => Self::UnlimitedStorage,
            "offscreen" => Self::Offscreen,
            "sidePanel" => Self::SidePanel,
            _ => Self::Unsupported(s.to_owned()),
        })
    }
    pub fn as_str(&self) -> &str {
        match self {
            Self::Storage => "storage",
            Self::ActiveTab => "activeTab",
            Self::Scripting => "scripting",
            Self::Tabs => "tabs",
            Self::Alarms => "alarms",
            Self::ContextMenus => "contextMenus",
            Self::Notifications => "notifications",
            Self::Bookmarks => "bookmarks",
            Self::History => "history",
            Self::Cookies => "cookies",
            Self::Downloads => "downloads",
            Self::WebRequest => "webRequest",
            Self::DeclarativeNetRequest => "declarativeNetRequest",
            Self::NativeMessaging => "nativeMessaging",
            Self::Debugger => "debugger",
            Self::Management => "management",
            Self::ClipboardRead => "clipboardRead",
            Self::ClipboardWrite => "clipboardWrite",
            Self::UnlimitedStorage => "unlimitedStorage",
            Self::Offscreen => "offscreen",
            Self::SidePanel => "sidePanel",
            Self::Unsupported(s) => s,
        }
    }
    /// Registry may grant only the bounded local storage capability. The
    /// actual API host separately enforces current key and storage limits.
    pub fn grant_supported(&self) -> bool {
        matches!(self, Self::Storage)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunAt {
    DocumentStart,
    DocumentEnd,
    DocumentIdle,
}
#[derive(Clone, Debug)]
pub struct ContentScript {
    matches: Vec<HostPattern>,
    exclude_matches: Vec<HostPattern>,
    js: Vec<PackagePath>,
    css: Vec<PackagePath>,
    run_at: RunAt,
    all_frames: bool,
}
impl ContentScript {
    pub fn matches(&self) -> &[HostPattern] {
        &self.matches
    }
    pub fn exclude_matches(&self) -> &[HostPattern] {
        &self.exclude_matches
    }
    pub fn js(&self) -> &[PackagePath] {
        &self.js
    }
    pub fn css(&self) -> &[PackagePath] {
        &self.css
    }
    pub fn run_at(&self) -> RunAt {
        self.run_at
    }
    pub fn all_frames(&self) -> bool {
        self.all_frames
    }
}
#[derive(Clone, Debug)]
pub struct Action {
    pub default_title: Option<String>,
    pub default_popup: Option<PackagePath>,
    pub default_icons: Vec<PackagePath>,
}
#[derive(Clone, Debug)]
pub struct Background {
    pub service_worker: PackagePath,
    pub module: bool,
}
#[derive(Clone, Debug)]
pub struct Manifest {
    name: String,
    version: String,
    description: Option<String>,
    permissions: BTreeSet<Permission>,
    optional_permissions: BTreeSet<Permission>,
    host_permissions: BTreeSet<HostPattern>,
    optional_host_permissions: BTreeSet<HostPattern>,
    content_scripts: Vec<ContentScript>,
    action: Option<Action>,
    background: Option<Background>,
    icons: Vec<PackagePath>,
    pub(crate) declared_key: Option<String>,
    pub(crate) declared_files: BTreeSet<PackagePath>,
}
impl Manifest {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }
    pub fn permissions(&self) -> &BTreeSet<Permission> {
        &self.permissions
    }
    pub fn optional_permissions(&self) -> &BTreeSet<Permission> {
        &self.optional_permissions
    }
    pub fn host_permissions(&self) -> &BTreeSet<HostPattern> {
        &self.host_permissions
    }
    pub fn optional_host_permissions(&self) -> &BTreeSet<HostPattern> {
        &self.optional_host_permissions
    }
    pub fn content_scripts(&self) -> &[ContentScript] {
        &self.content_scripts
    }
    pub fn action(&self) -> Option<&Action> {
        self.action.as_ref()
    }
    pub fn background(&self) -> Option<&Background> {
        self.background.as_ref()
    }
    pub fn icons(&self) -> &[PackagePath] {
        &self.icons
    }
    pub fn required_hosts(&self) -> BTreeSet<HostPattern> {
        self.host_permissions
            .iter()
            .cloned()
            .chain(
                self.content_scripts
                    .iter()
                    .flat_map(|s| s.matches.iter().cloned()),
            )
            .collect()
    }
    pub fn unsupported_required_permissions(&self) -> Vec<&Permission> {
        self.permissions
            .iter()
            .filter(|p| !p.grant_supported())
            .collect()
    }
}
// Reject duplicate JSON object keys at every level, rather than serde_json's
// normal last-wins object semantics. The parser itself bounds recursion.
struct Unique(Value);
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(UniVisitor)
    }
}
struct UniVisitor;
impl<'de> Visitor<'de> for UniVisitor {
    type Value = Unique;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded JSON without duplicate object names")
    }
    fn visit_bool<E: de::Error>(self, b: bool) -> Result<Unique, E> {
        Ok(Unique(Value::Bool(b)))
    }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Unique, E> {
        Ok(Unique(Value::Number(Number::from(v))))
    }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Unique, E> {
        Ok(Unique(Value::Number(Number::from(v))))
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Unique, E> {
        Number::from_f64(v)
            .map(|n| Unique(Value::Number(n)))
            .ok_or_else(|| E::custom("invalid number"))
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Unique, E> {
        if v.len() > 8192 {
            return Err(E::custom("string limit"));
        }
        Ok(Unique(Value::String(v.to_owned())))
    }
    fn visit_string<E: de::Error>(self, v: String) -> Result<Unique, E> {
        self.visit_str(&v)
    }
    fn visit_unit<E: de::Error>(self) -> Result<Unique, E> {
        Ok(Unique(Value::Null))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Unique, A::Error> {
        let mut out = Vec::new();
        while let Some(v) = a.next_element::<Unique>()? {
            if out.len() >= 1024 {
                return Err(de::Error::custom("array limit"));
            }
            out.push(v.0)
        }
        Ok(Unique(Value::Array(out)))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Unique, A::Error> {
        let mut out = Map::new();
        while let Some(k) = a.next_key::<String>()? {
            if k.len() > 128 || out.len() >= 256 || out.contains_key(&k) {
                return Err(de::Error::custom("duplicate key or object limit"));
            }
            let v = a.next_value::<Unique>()?;
            out.insert(k, v.0);
        }
        Ok(Unique(Value::Object(out)))
    }
}
fn object<'a>(v: &'a Value, field: &'static str) -> Result<&'a Map<String, Value>, Error> {
    v.as_object().ok_or(Error::InvalidManifest(field))
}
fn allowed(o: &Map<String, Value>, keys: &[&str], field: &'static str) -> Result<(), Error> {
    if o.keys().any(|k| !keys.contains(&k.as_str())) {
        return Err(Error::UnsupportedDeclaration(field));
    }
    Ok(())
}
fn text(v: &Value, max: usize, field: &'static str) -> Result<String, Error> {
    let s = v.as_str().ok_or(Error::InvalidManifest(field))?;
    if s.trim().is_empty()
        || s.chars().count() > max
        || s.chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
    {
        return Err(Error::InvalidManifest(field));
    }
    Ok(s.to_owned())
}
fn opt_text(o: &Map<String, Value>, k: &'static str, max: usize) -> Result<Option<String>, Error> {
    o.get(k).map(|v| text(v, max, k)).transpose()
}
fn array<'a>(o: &'a Map<String, Value>, k: &'static str, max: usize) -> Result<&'a [Value], Error> {
    match o.get(k) {
        None => Ok(&[]),
        Some(v) => {
            let a = v.as_array().ok_or(Error::InvalidManifest(k))?;
            if a.len() > max {
                return Err(Error::Limit(k));
            }
            Ok(a)
        }
    }
}
fn bool_field(o: &Map<String, Value>, k: &'static str) -> Result<bool, Error> {
    o.get(k)
        .map(|v| v.as_bool().ok_or(Error::InvalidManifest(k)))
        .transpose()
        .map(|b| b.unwrap_or(false))
}
fn parse_permissions(
    o: &Map<String, Value>,
    k: &'static str,
) -> Result<BTreeSet<Permission>, Error> {
    let mut out = BTreeSet::new();
    for v in array(o, k, 64)? {
        let p = Permission::parse(v.as_str().ok_or(Error::InvalidManifest(k))?)?;
        if !out.insert(p) {
            return Err(Error::InvalidManifest(k));
        }
    }
    Ok(out)
}
fn patterns(o: &Map<String, Value>, k: &'static str) -> Result<Vec<HostPattern>, Error> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for v in array(o, k, 64)? {
        let p = HostPattern::parse(v.as_str().ok_or(Error::InvalidManifest(k))?)?;
        if !seen.insert(p.clone()) {
            return Err(Error::InvalidManifest(k));
        }
        out.push(p)
    }
    Ok(out)
}
fn path(v: &Value, suffixes: &[&str]) -> Result<PackagePath, Error> {
    let p = PackagePath::parse(v.as_str().ok_or(Error::InvalidManifest("resource path"))?)?;
    let lower = p.as_str().to_ascii_lowercase();
    if !suffixes.iter().any(|s| lower.ends_with(s)) {
        return Err(Error::InvalidManifest("resource type"));
    }
    Ok(p)
}
fn paths(
    o: &Map<String, Value>,
    k: &'static str,
    suffixes: &[&str],
    declared: &mut BTreeSet<PackagePath>,
) -> Result<Vec<PackagePath>, Error> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for v in array(o, k, 32)? {
        let p = path(v, suffixes)?;
        if !seen.insert(p.clone()) {
            return Err(Error::InvalidManifest(k));
        }
        declared.insert(p.clone());
        out.push(p)
    }
    Ok(out)
}
fn icons(
    v: Option<&Value>,
    declared: &mut BTreeSet<PackagePath>,
    allow_single: bool,
) -> Result<Vec<PackagePath>, Error> {
    let Some(v) = v else { return Ok(vec![]) };
    let mut out = Vec::new();
    let image = [".png", ".jpg", ".jpeg", ".webp"];
    if allow_single && v.is_string() {
        out.push(path(v, &image)?)
    } else {
        let o = object(v, "icons")?;
        if o.len() > 32 {
            return Err(Error::Limit("icons"));
        }
        for (k, v) in o {
            if !k
                .parse::<u16>()
                .ok()
                .is_some_and(|n| (1..=1024).contains(&n))
            {
                return Err(Error::InvalidManifest("icon size"));
            }
            out.push(path(v, &image)?);
        }
    }
    for p in &out {
        declared.insert(p.clone());
    }
    Ok(out)
}
fn valid_version(s: &str) -> bool {
    let v: Vec<_> = s.split('.').collect();
    (1..=4).contains(&v.len())
        && v.iter().all(|p| {
            !p.is_empty()
                && p.bytes().all(|b| b.is_ascii_digit())
                && (p.len() == 1 || !p.starts_with('0'))
                && p.parse::<u16>().is_ok()
        })
        && v.iter().any(|p| *p != "0")
}
fn csp(v: &Value) -> Result<(), Error> {
    let o = object(v, "content_security_policy")?;
    allowed(o, &["extension_pages"], "content_security_policy")?;
    let policy = opt_text(o, "extension_pages", 2048)?
        .ok_or(Error::InvalidManifest("content_security_policy"))?;
    // Conservative local-only metadata subset. Do not pretend to implement
    // remote source, unsafe eval, inline JS, wasm or sandbox CSP behavior.
    let mut seen = BTreeSet::new();
    for directive in policy.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        let mut parts = directive.split_ascii_whitespace();
        let name = parts.next().unwrap();
        if ![
            "default-src",
            "script-src",
            "object-src",
            "style-src",
            "img-src",
            "font-src",
            "connect-src",
            "frame-src",
            "worker-src",
            "base-uri",
            "form-action",
        ]
        .contains(&name)
            || !seen.insert(name)
        {
            return Err(Error::UnsupportedDeclaration("content_security_policy"));
        }
        let args: Vec<_> = parts.collect();
        if args.is_empty()
            || args.iter().any(|s| !matches!(*s, "'self'" | "'none'"))
            || args.contains(&"'none'") && args.len() != 1
        {
            return Err(Error::UnsupportedDeclaration("content_security_policy"));
        }
    }
    Ok(())
}
pub(crate) fn parse_manifest(bytes: &[u8]) -> Result<Manifest, Error> {
    let value = serde_json::from_slice::<Unique>(bytes)
        .map_err(|_| Error::InvalidManifest("json or duplicate key"))?
        .0;
    let o = object(&value, "manifest")?;
    allowed(
        o,
        &[
            "manifest_version",
            "name",
            "version",
            "description",
            "short_name",
            "version_name",
            "author",
            "default_locale",
            "minimum_chrome_version",
            "homepage_url",
            "key",
            "permissions",
            "optional_permissions",
            "host_permissions",
            "optional_host_permissions",
            "content_scripts",
            "action",
            "background",
            "icons",
            "content_security_policy",
        ],
        "manifest field",
    )?;
    if o.get("manifest_version").and_then(Value::as_u64) != Some(3) {
        return Err(Error::InvalidManifest("manifest_version"));
    }
    let name = opt_text(o, "name", 75)?.ok_or(Error::InvalidManifest("name"))?;
    let version = opt_text(o, "version", 32)?
        .filter(|s| valid_version(s))
        .ok_or(Error::InvalidManifest("version"))?;
    let description = opt_text(o, "description", 132)?;
    for (field, cap) in [
        ("short_name", 24),
        ("version_name", 64),
        ("author", 128),
        ("default_locale", 32),
        ("minimum_chrome_version", 32),
        ("homepage_url", 2048),
    ] {
        let _ = opt_text(o, field, cap)?;
    }
    let permissions = parse_permissions(o, "permissions")?;
    let optional_permissions = parse_permissions(o, "optional_permissions")?;
    if !permissions.is_disjoint(&optional_permissions) {
        return Err(Error::InvalidManifest("duplicate permission declaration"));
    }
    let host_permissions = patterns(o, "host_permissions")?
        .into_iter()
        .collect::<BTreeSet<_>>();
    let optional_host_permissions = patterns(o, "optional_host_permissions")?
        .into_iter()
        .collect::<BTreeSet<_>>();
    if !host_permissions.is_disjoint(&optional_host_permissions) {
        return Err(Error::InvalidManifest("duplicate host declaration"));
    }
    let mut declared_files = BTreeSet::new();
    let mut content_scripts = Vec::new();
    for entry in array(o, "content_scripts", 32)? {
        let e = object(entry, "content_scripts")?;
        allowed(
            e,
            &[
                "matches",
                "exclude_matches",
                "js",
                "css",
                "run_at",
                "all_frames",
                "world",
                "match_about_blank",
                "match_origin_as_fallback",
            ],
            "content script field",
        )?;
        let matches = patterns(e, "matches")?;
        if matches.is_empty() {
            return Err(Error::InvalidManifest("content scripts matches"));
        }
        let exclude_matches = patterns(e, "exclude_matches")?;
        let js = paths(e, "js", &[".js", ".mjs"], &mut declared_files)?;
        let css = paths(e, "css", &[".css"], &mut declared_files)?;
        if js.is_empty() && css.is_empty() {
            return Err(Error::InvalidManifest("content scripts files"));
        }
        if bool_field(e, "match_about_blank")? || bool_field(e, "match_origin_as_fallback")? {
            return Err(Error::UnsupportedDeclaration("related frame injection"));
        }
        if opt_text(e, "world", 16)?.is_some_and(|s| s != "ISOLATED") {
            return Err(Error::UnsupportedDeclaration("MAIN world"));
        }
        let run_at = match opt_text(e, "run_at", 32)?
            .as_deref()
            .unwrap_or("document_idle")
        {
            "document_start" => RunAt::DocumentStart,
            "document_end" => RunAt::DocumentEnd,
            "document_idle" => RunAt::DocumentIdle,
            _ => return Err(Error::InvalidManifest("run_at")),
        };
        content_scripts.push(ContentScript {
            matches,
            exclude_matches,
            js,
            css,
            run_at,
            all_frames: bool_field(e, "all_frames")?,
        });
    }
    let action = if let Some(v) = o.get("action") {
        let a = object(v, "action")?;
        allowed(
            a,
            &["default_title", "default_popup", "default_icon"],
            "action field",
        )?;
        let default_title = opt_text(a, "default_title", 128)?;
        let default_popup = a
            .get("default_popup")
            .map(|v| path(v, &[".html", ".htm"]))
            .transpose()?;
        if let Some(p) = &default_popup {
            declared_files.insert(p.clone());
        }
        let default_icons = icons(a.get("default_icon"), &mut declared_files, true)?;
        Some(Action {
            default_title,
            default_popup,
            default_icons,
        })
    } else {
        None
    };
    let background = if let Some(v) = o.get("background") {
        let a = object(v, "background")?;
        allowed(a, &["service_worker", "type"], "background field")?;
        let service_worker = path(
            a.get("service_worker")
                .ok_or(Error::InvalidManifest("service_worker"))?,
            &[".js", ".mjs"],
        )?;
        let module = match opt_text(a, "type", 16)?.as_deref() {
            None | Some("classic") => false,
            Some("module") => true,
            _ => return Err(Error::InvalidManifest("background type")),
        };
        declared_files.insert(service_worker.clone());
        Some(Background {
            service_worker,
            module,
        })
    } else {
        None
    };
    if content_scripts
        .iter()
        .flat_map(|s| s.matches.iter())
        .any(|p| optional_host_permissions.contains(p))
    {
        return Err(Error::InvalidManifest(
            "optional host duplicates required content match",
        ));
    }
    let icons = icons(o.get("icons"), &mut declared_files, false)?;
    if let Some(v) = o.get("content_security_policy") {
        csp(v)?
    }
    let declared_key = opt_text(o, "key", 8192)?;
    if declared_files.len() > 512 {
        return Err(Error::Limit("declared files"));
    }
    Ok(Manifest {
        name,
        version,
        description,
        permissions,
        optional_permissions,
        host_permissions,
        optional_host_permissions,
        content_scripts,
        action,
        background,
        icons,
        declared_key,
        declared_files,
    })
}
