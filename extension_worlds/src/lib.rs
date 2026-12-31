//! Explicit trusted-local-fixture extension content worlds. Not an OS sandbox, extension store,
//! live browsing injection, full DOM/CSP implementation, or public network execution permission.
#![forbid(unsafe_code)]
use space_browser::html::{self, Document, ScanMode};
use space_browser_extension_api::{
    ApiError, ContextKind, DocumentIdentity,
    trusted_fixture::{Binding, BindingError, FixtureRegistry, FixtureRuntime},
};
use space_browser_extensions::{
    ExtensionKey, PackageDigest, Permission, Registry, RegistryIdentity, RunAt,
};
use space_browser_js::{DocumentKey, Limits, Origin, Realm, ResultValue};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
use url::Url;

const MAX_FRAMES: usize = 8;
const MAX_FRAME_IDENTITIES: usize = 64;
const MAX_REALMS: usize = 16;
const MAX_SCRIPT_FILES: usize = 8;
const MAX_SCRIPT_BYTES: usize = 256 * 1024;
const MAX_DOCUMENT_BYTES: usize = 256 * 1024;
static NEXT_HOST: AtomicU64 = AtomicU64::new(1);

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Policy {
    TrustedLocalFixture,
    RemotePageOrThirdParty,
}
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Error {
    UnsupportedExecution,
    InvalidDocument,
    StaleDocument,
    StaleExtension,
    ForeignRegistry,
    NoMatchingDeclaration,
    UnsupportedDeclaration,
    AlreadyInjected,
    InvalidPackageScript,
    Limit,
    Engine(space_browser_js::Error),
    RuntimeUnavailable,
    RuntimeApi(ApiError),
    RuntimeBinding(BindingError),
}
impl From<space_browser_js::Error> for Error {
    fn from(value: space_browser_js::Error) -> Self {
        Self::Engine(value)
    }
}
impl From<ApiError> for Error {
    fn from(e: ApiError) -> Self {
        Self::RuntimeApi(e)
    }
}
impl From<BindingError> for Error {
    fn from(e: BindingError) -> Self {
        Self::RuntimeBinding(e)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "extension world: {self:?}")
    }
}
impl std::error::Error for Error {}

/// Private host namespace prevents replay from another host that reused frame/navigation IDs.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct DocumentHandle {
    host: u64,
    frame: u64,
    navigation: u64,
}
impl DocumentHandle {
    pub fn frame(&self) -> u64 {
        self.frame
    }
    pub fn navigation(&self) -> u64 {
        self.navigation
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorldHandle {
    document: DocumentHandle,
    extension: ExtensionKey,
}
impl WorldHandle {
    pub fn document(&self) -> &DocumentHandle {
        &self.document
    }
    pub fn extension(&self) -> &ExtensionKey {
        &self.extension
    }
    /// A logical identity, not a handled URL scheme or a fetch origin.
    pub fn extension_origin(&self) -> String {
        self.extension.id().origin()
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Injection {
    pub world: WorldHandle,
    pub executed_files: usize,
}
/// A distinct trusted-host decision for this exact original local fixture package and document.
/// Installation consent is not execution approval. No JS or UI-facing constructor is provided.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum FixtureSource {
    OriginalLocalFixture,
    DownloadedOrThirdParty,
}
#[derive(Debug)]
pub struct FixtureExecutionApproval {
    registry: RegistryIdentity,
    document: DocumentHandle,
    extension: ExtensionKey,
    digest: PackageDigest,
}
struct World {
    handle: WorldHandle,
    binding: Option<Binding>,
    realm: Realm,
}
struct Frame {
    handle: DocumentHandle,
    url: Url,
    document: Document,
    page: Realm,
    extensions: BTreeMap<ExtensionKey, World>,
}
struct RuntimeConnection {
    registry: FixtureRegistry,
    runtime: FixtureRuntime,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimeDispatchFailure {
    pub world: WorldHandle,
    pub error: BindingError,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimePumpReport {
    pub processed_requests: usize,
    pub delivered_events: usize,
    pub retired_worlds: usize,
    /// Failed callbacks retire their whole fixture realm; never report success.
    pub failures: Vec<RuntimeDispatchFailure>,
}
/// One trusted host manages bounded document lifetime and isolated JS runtimes.
/// No raw realm/context, arbitrary package source, filesystem, network or storage object is exposed.
/// Optional admitted original-fixture runtime uses the exact world lifetime,
/// host namespace, registry key and actual permission; a logical origin string alone
/// never grants authority.
pub struct Worlds {
    host: u64,
    registry: RegistryIdentity,
    runtime: Option<RuntimeConnection>,
    frames: BTreeMap<u64, Frame>,
    last_navigation: BTreeMap<u64, u64>,
}
impl Worlds {
    pub fn new(registry: &Registry) -> Result<Self, Error> {
        let host = NEXT_HOST
            .try_update(Ordering::AcqRel, Ordering::Acquire, |x| x.checked_add(1))
            .map_err(|_| Error::Limit)?;
        Ok(Self {
            host,
            registry: registry.identity(),
            runtime: None,
            frames: BTreeMap::new(),
            last_navigation: BTreeMap::new(),
        })
    }
    /// Opt-in integration for original local fixtures only. Registry identity
    /// is shared exactly with the authoritative extension runtime; no raw
    /// Realm/Context or generic JS binding is exposed by Worlds.
    pub fn with_runtime(registry: FixtureRegistry, runtime: FixtureRuntime) -> Result<Self, Error> {
        let mut worlds = {
            let reg = registry.try_borrow().map_err(|_| ApiError::Busy)?;
            let h = runtime.try_borrow().map_err(|_| ApiError::Busy)?;
            if h.registry_identity() != reg.identity() {
                return Err(Error::ForeignRegistry);
            }
            Self::new(&reg)?
        };
        worlds.runtime = Some(RuntimeConnection { registry, runtime });
        Ok(worlds)
    }

    fn verify_registry(&self, registry: &Registry) -> Result<(), Error> {
        if self.registry != registry.identity() {
            return Err(Error::ForeignRegistry);
        }
        Ok(())
    }
    fn frame(&self, handle: &DocumentHandle) -> Result<&Frame, Error> {
        self.frames
            .get(&handle.frame)
            .filter(|frame| &frame.handle == handle)
            .ok_or(Error::StaleDocument)
    }
    fn frame_mut(&mut self, handle: &DocumentHandle) -> Result<&mut Frame, Error> {
        self.frames
            .get_mut(&handle.frame)
            .filter(|frame| &frame.handle == handle)
            .ok_or(Error::StaleDocument)
    }
    fn realm_count(&self) -> usize {
        self.frames.values().map(|f| 1 + f.extensions.len()).sum()
    }
    /// Only call from trusted host code with an owned, approved local fixture. The URL is matching
    /// metadata, not loaded/fetched by this API. Frames other than top-level and remote pages fail
    /// closed; no real website or third-party extension script may ever use this fixture path.
    pub fn navigate(
        &mut self,
        frame: u64,
        navigation: u64,
        url: &str,
        html_bytes: &[u8],
        top_level: bool,
        policy: Policy,
    ) -> Result<DocumentHandle, Error> {
        if policy != Policy::TrustedLocalFixture || !top_level {
            return Err(Error::UnsupportedExecution);
        }
        if frame == 0
            || navigation == 0
            || html_bytes.len() > MAX_DOCUMENT_BYTES
            || url.len() > 2048
        {
            return Err(Error::InvalidDocument);
        }
        let parsed = Url::parse(url).map_err(|_| Error::InvalidDocument)?;
        if !matches!(parsed.scheme(), "http" | "https")
            || parsed.host().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.fragment().is_some()
            || parsed.as_str() != url
        {
            return Err(Error::InvalidDocument);
        }
        if self
            .last_navigation
            .get(&frame)
            .is_some_and(|last| navigation <= *last)
        {
            return Err(Error::StaleDocument);
        }
        if !self.last_navigation.contains_key(&frame)
            && self.last_navigation.len() >= MAX_FRAME_IDENTITIES
        {
            return Err(Error::Limit);
        }
        if !self.frames.contains_key(&frame)
            && (self.frames.len() >= MAX_FRAMES || self.realm_count() >= MAX_REALMS)
        {
            return Err(Error::Limit);
        }
        // A new accepted navigation invalidates the old page and extension worlds even if parsing
        // the replacement fails. There is no implicit reuse of an old realm.
        self.frames.remove(&frame);
        self.last_navigation.insert(frame, navigation);
        let document = html::parse(html_bytes, html::Limits::default(), ScanMode::Auto)
            .map_err(|_| Error::InvalidDocument)?;
        let key = DocumentKey::new(frame, navigation, Origin::fixture("page_world")?)?;
        let page = Realm::new_fixture(key, &document, Limits::default())?;
        let handle = DocumentHandle {
            host: self.host,
            frame,
            navigation,
        };
        self.frames.insert(
            frame,
            Frame {
                handle: handle.clone(),
                url: parsed,
                document,
                page,
                extensions: BTreeMap::new(),
            },
        );
        Ok(handle)
    }
    /// Trusted page fixture test code only; never executes in an extension's realm.
    pub fn evaluate_page_fixture(
        &mut self,
        handle: &DocumentHandle,
        source: &str,
    ) -> Result<ResultValue, Error> {
        let page = &mut self.frame_mut(handle)?.page;
        let key = page.key().clone();
        Ok(page.evaluate(&key, source)?)
    }
    /// Drop revoked/upgraded extension realms. Every injection and capability check also validates
    /// the actual registry key, so a stale realm cannot regain authority while waiting for cleanup.
    pub fn synchronize_registry(&mut self, registry: &Registry) -> Result<usize, Error> {
        self.verify_registry(registry)?;
        let mut removed = 0;
        for frame in self.frames.values_mut() {
            let before = frame.extensions.len();
            frame.extensions.retain(|key, world| {
                registry.is_current(key)
                    && !world.realm.poisoned()
                    && world.binding.as_ref().is_none_or(Binding::alive)
            });
            removed += before - frame.extensions.len();
        }
        Ok(removed)
    }
    /// Separate admission by trusted host code for an original locally authored fixture. This
    /// is not an install or download route, and must never be exposed to untrusted script/UI.
    /// Captures the exact immutable package digest, registry and document generation.
    pub fn approve_fixture_execution(
        &self,
        registry: &Registry,
        handle: &DocumentHandle,
        extension: &ExtensionKey,
        source: FixtureSource,
    ) -> Result<FixtureExecutionApproval, Error> {
        self.verify_registry(registry)?;
        if source != FixtureSource::OriginalLocalFixture {
            return Err(Error::UnsupportedExecution);
        }
        self.frame(handle)?;
        let package = registry.package(extension).ok_or(Error::StaleExtension)?;
        Ok(FixtureExecutionApproval {
            registry: self.registry,
            document: handle.clone(),
            extension: extension.clone(),
            digest: package.digest(),
        })
    }
    /// Execute only approved immutable manifest-declared JS files in their listed order. Initial
    /// fixture policy has one explicit completed top-level document stage (`document_idle`). CSS,
    /// start/end timing, main-world injection, service workers and third-party code are unsupported.
    pub fn inject(
        &mut self,
        registry: &Registry,
        approval: FixtureExecutionApproval,
    ) -> Result<Injection, Error> {
        self.verify_registry(registry)?;
        if approval.registry != self.registry {
            return Err(Error::ForeignRegistry);
        }
        self.synchronize_registry(registry)?;
        let handle = &approval.document;
        let extension = &approval.extension;
        let package = registry.package(extension).ok_or(Error::StaleExtension)?;
        if package.digest() != approval.digest {
            return Err(Error::StaleExtension);
        }
        let frame = self.frame(handle)?;
        if frame.extensions.contains_key(extension) {
            return Err(Error::AlreadyInjected);
        }
        if self.realm_count() >= MAX_REALMS {
            return Err(Error::Limit);
        }
        let declarations = registry.content_scripts_for(extension, frame.url.as_str(), true);
        if declarations.is_empty() {
            return Err(Error::NoMatchingDeclaration);
        }
        let mut scripts = Vec::new();
        let mut bytes = 0usize;
        for declaration in declarations {
            if declaration.run_at() != RunAt::DocumentIdle || !declaration.css().is_empty() {
                return Err(Error::UnsupportedDeclaration);
            }
            for path in declaration.js() {
                let content = package.file(path).ok_or(Error::InvalidPackageScript)?;
                bytes = bytes.checked_add(content.len()).ok_or(Error::Limit)?;
                if scripts.len() >= MAX_SCRIPT_FILES
                    || bytes > MAX_SCRIPT_BYTES
                    || content.len() > Limits::default().source_bytes
                {
                    return Err(Error::Limit);
                }
                scripts
                    .push(std::str::from_utf8(content).map_err(|_| Error::InvalidPackageScript)?);
            }
        }
        if scripts.is_empty() {
            return Err(Error::UnsupportedDeclaration);
        }
        let realm_identity = format!(
            "ext_{}_{}_{}",
            extension.id().as_str(),
            extension.generation(),
            self.host
        );
        let key = DocumentKey::new(
            handle.frame,
            handle.navigation,
            Origin::fixture(&realm_identity)?,
        )?;
        let mut realm = Realm::new_fixture(key.clone(), &frame.document, Limits::default())?;
        // Preserve the existing original-fixture dynamic-code restriction,
        // never treating it as an OS/browser security sandbox.
        realm.install_binding(&key, |ctx, _| ctx.eval::<(), _>(DISABLE_DYNAMIC_CODE))?;
        let binding = if let Some(connection) = &self.runtime {
            let identity = DocumentIdentity {
                host: self.host,
                frame: handle.frame,
                navigation: handle.navigation,
                kind: ContextKind::ContentScript,
            };
            // Actual World approval and immutable matching scripts have just
            // been verified above. Runtime independently validates current
            // registry identity/digest/top-level idle declaration again.
            let token = connection
                .runtime
                .try_borrow_mut()
                .map_err(|_| ApiError::Busy)?
                .attach_admitted_content_script(
                    registry,
                    extension,
                    identity,
                    approval.digest,
                    frame.url.as_str(),
                    true,
                )?;
            match Binding::install(
                &mut realm,
                &key,
                identity,
                connection.runtime.clone(),
                connection.registry.clone(),
                token,
            ) {
                Ok(binding) => Some(binding),
                Err(e) => {
                    if let Ok(mut h) = connection.runtime.try_borrow_mut() {
                        h.detach(token);
                    }
                    return Err(e.into());
                }
            }
        } else {
            None
        };
        // API is already installed in this exact isolated Realm before any
        // original approved script executes. If any later script fails, Drop
        // retires the binding and cancels every unprocessed request.
        for script in &scripts {
            realm.evaluate_fixture_script(&key, script)?;
        }
        let count = scripts.len();
        let world = WorldHandle {
            document: handle.clone(),
            extension: extension.clone(),
        };
        self.frame_mut(handle)?.extensions.insert(
            extension.clone(),
            World {
                handle: world.clone(),
                binding,
                realm,
            },
        );
        Ok(Injection {
            world,
            executed_files: count,
        })
    }
    pub fn is_live(&self, registry: &Registry, world: &WorldHandle) -> bool {
        self.verify_registry(registry).is_ok()
            && registry.is_current(&world.extension)
            && self.frame(&world.document).is_ok_and(|f| {
                f.extensions.get(&world.extension).is_some_and(|w| {
                    &w.handle == world
                        && !w.realm.poisoned()
                        && w.binding.as_ref().is_none_or(Binding::alive)
                })
            })
    }
    /// Real registry permission for this live admitted world; the optional
    /// typed fixture runtime also rechecks permission on each operation.
    pub fn authorize(
        &self,
        registry: &Registry,
        world: &WorldHandle,
        permission: Permission,
    ) -> bool {
        self.is_live(registry, world) && registry.has_permission(&world.extension, permission)
    }
    /// Explicit bounded host turn: apply requests and deliver their actual
    /// callback events only to current admitted Worlds. No JS microtasks,
    /// background worker scheduling or synchronous fake response.
    pub fn pump_runtime(
        &mut self,
        registry: &Registry,
        now_ms: u64,
        max_requests: usize,
        max_events: usize,
        budget: Duration,
    ) -> Result<RuntimePumpReport, Error> {
        self.verify_registry(registry)?;
        if self.runtime.is_none() {
            return Err(Error::RuntimeUnavailable);
        }
        let mut report = RuntimePumpReport {
            processed_requests: 0,
            delivered_events: 0,
            retired_worlds: self.synchronize_registry(registry)?,
            failures: Vec::new(),
        };
        let deadline = Instant::now()
            .checked_add(budget.min(Duration::from_millis(100)))
            .ok_or(Error::Limit)?;
        if budget.is_zero() {
            return Ok(report);
        }
        let connection = self.runtime.as_ref().ok_or(Error::RuntimeUnavailable)?;
        report.processed_requests = connection
            .runtime
            .try_borrow_mut()
            .map_err(|_| ApiError::Busy)?
            .pump(registry, now_ms, max_requests.min(32))?;
        let max_events = max_events.min(64);
        // One event per world per round, bounded by deadline and count.
        while report.delivered_events < max_events && Instant::now() < deadline {
            let mut progress = false;
            let mut failed = Vec::new();
            for frame in self.frames.values_mut() {
                for (key, world) in &mut frame.extensions {
                    if report.delivered_events >= max_events || Instant::now() >= deadline {
                        break;
                    }
                    let Some(binding) = world.binding.as_mut() else {
                        continue;
                    };
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    match binding.dispatch_one(&mut world.realm, remaining) {
                        Ok(true) => {
                            report.delivered_events += 1;
                            progress = true;
                        }
                        Ok(false) => {}
                        Err(error) => {
                            failed.push((
                                frame.handle.frame,
                                key.clone(),
                                RuntimeDispatchFailure {
                                    world: world.handle.clone(),
                                    error,
                                },
                            ));
                        }
                    }
                }
            }
            for (frame, key, failure) in failed {
                if self
                    .frames
                    .get_mut(&frame)
                    .and_then(|f| f.extensions.remove(&key))
                    .is_some()
                {
                    report.retired_worlds += 1;
                }
                report.failures.push(failure);
            }
            if !progress {
                break;
            }
        }
        Ok(report)
    }

    pub fn close(&mut self, handle: &DocumentHandle) -> Result<(), Error> {
        self.frame(handle)?;
        self.frames.remove(&handle.frame);
        Ok(())
    }
}

const DISABLE_DYNAMIC_CODE: &str = r#"
(() => {
  'use strict';
  const prototypes = [Object.getPrototypeOf(function(){}), Object.getPrototypeOf(async function(){}),
    Object.getPrototypeOf(function*(){}), Object.getPrototypeOf(async function*(){})];
  for (const prototype of prototypes) Object.defineProperty(prototype, 'constructor', {value:undefined,writable:false,configurable:false});
  for (const name of ['eval','Function']) Object.defineProperty(globalThis,name,{value:undefined,writable:false,configurable:false});
})();
"#;
#[cfg(test)]
mod tests;
