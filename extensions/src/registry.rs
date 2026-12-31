//! Trusted installation/permission generation authority. No API execution.
use crate::{
    ContentScript, Error, ExtensionId, HostPattern, InstallPreview, Package, PackageDigest,
    Permission,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT_REGISTRY: AtomicU64 = AtomicU64::new(1);
static NEXT_INSTALLATION: AtomicU64 = AtomicU64::new(1);
fn unique(counter: &AtomicU64) -> Result<u64, Error> {
    counter
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
        .map_err(|_| Error::RegistryLimit)
}
const MAX_INSTALLED: usize = 32;
const MAX_IDENTITIES: usize = 256;
const MAX_TOTAL_PACKAGE_BYTES: usize = 64 * 1024 * 1024;
/// Opaque registry-instance identity for trusted runtime hosts. Equality only;
/// never a source of extension capability or a public namespace constructor.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct RegistryIdentity(u64);
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ExtensionKey {
    id: ExtensionId,
    generation: u64,
    registry: u64,
}
impl ExtensionKey {
    pub fn id(&self) -> &ExtensionId {
        &self.id
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
}
/// Construct only in the trusted UI after displaying and receiving explicit
/// approval for this exact package digest and exact requested rights.
#[derive(Clone, Debug)]
pub struct InstallApproval {
    pub id: ExtensionId,
    pub digest: PackageDigest,
    pub required_permissions: BTreeSet<Permission>,
    pub required_hosts: BTreeSet<HostPattern>,
    pub optional_permissions: BTreeSet<Permission>,
    pub optional_hosts: BTreeSet<HostPattern>,
    pub approve_broad_hosts: bool,
}
#[derive(Clone, Debug)]
pub struct OptionalApproval {
    pub key: ExtensionKey,
    pub digest: PackageDigest,
    pub permissions: BTreeSet<Permission>,
    pub hosts: BTreeSet<HostPattern>,
    pub approve_broad_hosts: bool,
}
struct Identity {
    source: [u8; 32],
    last_generation: u64,
    installation_epoch: u64,
}
struct Installed {
    package: Package,
    key: ExtensionKey,
    epoch: u64,
    permissions: BTreeSet<Permission>,
    hosts: BTreeSet<HostPattern>,
}
/// One trusted host's registry. No external extension web store, remote
/// download, extension page URL handling or execution grant is implied.
pub struct Registry {
    registry: u64,
    identities: BTreeMap<ExtensionId, Identity>,
    installed: BTreeMap<ExtensionId, Installed>,
}
impl Default for Registry {
    fn default() -> Self {
        Self::new()
    }
}
impl Registry {
    pub fn new() -> Self {
        Self {
            registry: unique(&NEXT_REGISTRY).unwrap_or(0),
            identities: BTreeMap::new(),
            installed: BTreeMap::new(),
        }
    }
    pub fn identity(&self) -> RegistryIdentity {
        RegistryIdentity(self.registry)
    }
    pub fn current_key(&self, id: &ExtensionId) -> Option<ExtensionKey> {
        self.installed.get(id).map(|p| p.key.clone())
    }
    pub fn installed_keys(&self) -> impl Iterator<Item = &ExtensionKey> {
        self.installed.values().map(|p| &p.key)
    }
    fn current(&self, key: &ExtensionKey) -> Option<&Installed> {
        self.installed.get(key.id()).filter(|p| &p.key == key)
    }
    pub fn is_current(&self, key: &ExtensionKey) -> bool {
        self.current(key).is_some()
    }
    pub fn installation_epoch(&self, key: &ExtensionKey) -> Option<u64> {
        self.current(key).map(|p| p.epoch)
    }
    pub fn package(&self, key: &ExtensionKey) -> Option<&Package> {
        self.current(key).map(|p| &p.package)
    }
    pub fn has_permission(&self, key: &ExtensionKey, permission: Permission) -> bool {
        permission.grant_supported()
            && self
                .current(key)
                .is_some_and(|p| p.permissions.contains(&permission))
    }
    pub fn granted_permissions(&self, key: &ExtensionKey) -> Option<&BTreeSet<Permission>> {
        self.current(key).map(|p| &p.permissions)
    }
    pub fn granted_hosts(&self, key: &ExtensionKey) -> Option<&BTreeSet<HostPattern>> {
        self.current(key).map(|p| &p.hosts)
    }
    /// Manifest host permission metadata only; no network or data access
    /// is available from this registry. Declarative script matches do not
    /// grant general origin operations.
    pub fn host_matches(&self, key: &ExtensionKey, url: &str) -> bool {
        self.current(key).is_some_and(|p| {
            p.hosts.iter().any(|h| {
                (p.package.manifest().host_permissions().contains(h)
                    || p.package.manifest().optional_host_permissions().contains(h))
                    && h.matches_host(url)
            })
        })
    }
    /// Read-only candidate list for future isolated, explicitly authorized
    /// host fixtures. Never dispatches a script, creates a realm or grants
    /// a broader host permission. A separate host must authorize the actual
    /// current document/fixture and execution mode.
    pub fn content_scripts_for(
        &self,
        key: &ExtensionKey,
        url: &str,
        top_level: bool,
    ) -> Vec<&ContentScript> {
        let Some(p) = self.current(key) else {
            return vec![];
        };
        p.package
            .manifest()
            .content_scripts()
            .iter()
            .filter(|s| {
                (top_level || s.all_frames())
                    && !s.exclude_matches().iter().any(|h| h.matches_content(url))
                    && s.matches()
                        .iter()
                        .any(|h| p.hosts.contains(h) && h.matches_content(url))
            })
            .collect()
    }
    pub fn install(
        &mut self,
        preview: InstallPreview,
        approval: InstallApproval,
    ) -> Result<ExtensionKey, Error> {
        if self.registry == 0 {
            return Err(Error::RegistryLimit);
        }
        let package = preview.package;
        let manifest = package.manifest();
        let required_hosts = manifest.required_hosts();
        if approval.id != package.id
            || approval.digest != package.digest
            || approval.required_permissions != *manifest.permissions()
            || approval.required_hosts != required_hosts
            || !approval
                .optional_permissions
                .is_subset(manifest.optional_permissions())
            || !approval
                .optional_hosts
                .is_subset(manifest.optional_host_permissions())
        {
            return Err(Error::ApprovalMismatch);
        }
        let permissions = approval
            .required_permissions
            .union(&approval.optional_permissions)
            .cloned()
            .collect::<BTreeSet<_>>();
        let hosts = approval
            .required_hosts
            .union(&approval.optional_hosts)
            .cloned()
            .collect::<BTreeSet<_>>();
        validate_grants(&permissions, &hosts, approval.approve_broad_hosts)?;
        let id = package.id.clone();
        if self
            .installed
            .values()
            .any(|p| p.package.source == package.source && p.package.id != id)
        {
            return Err(Error::IdentityCollision);
        }
        let existing = self.installed.get(&id);
        if existing.is_none() && self.installed.len() >= MAX_INSTALLED {
            return Err(Error::RegistryLimit);
        }
        let total = self
            .installed
            .values()
            .map(|p| p.package.total)
            .sum::<usize>()
            .saturating_sub(existing.map_or(0, |p| p.package.total));
        if total + package.total > MAX_TOTAL_PACKAGE_BYTES {
            return Err(Error::RegistryLimit);
        }
        if let Some(identity) = self.identities.get(&id) {
            if identity.source != package.source {
                return Err(Error::IdentityCollision);
            }
        } else if self.identities.len() >= MAX_IDENTITIES {
            return Err(Error::RegistryLimit);
        }
        let identity = self.identities.entry(id.clone()).or_insert(Identity {
            source: package.source,
            last_generation: 0,
            installation_epoch: 0,
        });
        let generation = identity
            .last_generation
            .checked_add(1)
            .ok_or(Error::RegistryLimit)?;
        let epoch = if existing.is_some() {
            identity.installation_epoch
        } else {
            unique(&NEXT_INSTALLATION)?
        };
        identity.last_generation = generation;
        identity.installation_epoch = epoch;
        let key = ExtensionKey {
            id: id.clone(),
            generation,
            registry: self.registry,
        };
        self.installed.insert(
            id,
            Installed {
                package,
                key: key.clone(),
                epoch,
                permissions,
                hosts,
            },
        );
        Ok(key)
    }
    fn rotate(
        &mut self,
        key: &ExtensionKey,
        permissions: BTreeSet<Permission>,
        hosts: BTreeSet<HostPattern>,
    ) -> Result<ExtensionKey, Error> {
        if !self.is_current(key) {
            return Err(Error::StaleKey);
        }
        let identity = self.identities.get_mut(key.id()).ok_or(Error::StaleKey)?;
        let generation = identity
            .last_generation
            .checked_add(1)
            .ok_or(Error::RegistryLimit)?;
        identity.last_generation = generation;
        let new_key = ExtensionKey {
            id: key.id.clone(),
            generation,
            registry: self.registry,
        };
        let installed = self.installed.get_mut(key.id()).ok_or(Error::StaleKey)?;
        installed.key = new_key.clone();
        installed.permissions = permissions;
        installed.hosts = hosts;
        Ok(new_key)
    }
    /// Replace optional selections only after a new explicit trusted approval
    /// for the exact current key and digest. A revoked required grant stays
    /// revoked; optional requests must be declared and supported.
    pub fn set_optional(
        &mut self,
        key: &ExtensionKey,
        approval: OptionalApproval,
    ) -> Result<ExtensionKey, Error> {
        let p = self.current(key).ok_or(Error::StaleKey)?;
        let manifest = p.package.manifest();
        if approval.key != *key
            || approval.digest != p.package.digest
            || !approval
                .permissions
                .is_subset(manifest.optional_permissions())
            || !approval
                .hosts
                .is_subset(manifest.optional_host_permissions())
        {
            return Err(Error::ApprovalMismatch);
        }
        validate_grants(
            &approval.permissions,
            &approval.hosts,
            approval.approve_broad_hosts,
        )?;
        let required_hosts = manifest.required_hosts();
        let mut permissions = p
            .permissions
            .intersection(manifest.permissions())
            .cloned()
            .collect::<BTreeSet<_>>();
        permissions.extend(approval.permissions);
        let mut hosts = p
            .hosts
            .intersection(&required_hosts)
            .cloned()
            .collect::<BTreeSet<_>>();
        hosts.extend(approval.hosts);
        if permissions == p.permissions && hosts == p.hosts {
            return Ok(key.clone());
        }
        self.rotate(key, permissions, hosts)
    }
    /// Withdraw any granted permission or host pattern without implying an
    /// uninstall. Every actual rights change invalidates the old generation.
    pub fn revoke_permission(
        &mut self,
        key: &ExtensionKey,
        permission: &Permission,
    ) -> Result<ExtensionKey, Error> {
        let p = self.current(key).ok_or(Error::StaleKey)?;
        let mut permissions = p.permissions.clone();
        if !permissions.remove(permission) {
            return Ok(key.clone());
        }
        self.rotate(key, permissions, p.hosts.clone())
    }
    pub fn revoke_host(
        &mut self,
        key: &ExtensionKey,
        host: &HostPattern,
    ) -> Result<ExtensionKey, Error> {
        let p = self.current(key).ok_or(Error::StaleKey)?;
        let mut hosts = p.hosts.clone();
        if !hosts.remove(host) {
            return Ok(key.clone());
        }
        self.rotate(key, p.permissions.clone(), hosts)
    }
    /// Explicit trusted uninstall; retain identity/generation tombstone to
    /// prevent a different root declaring the same public key from inheriting
    /// data. Storage host must clear the corresponding installation epoch.
    pub fn uninstall(&mut self, key: &ExtensionKey) -> Result<(), Error> {
        if !self.is_current(key) {
            return Err(Error::StaleKey);
        }
        self.installed.remove(key.id());
        Ok(())
    }
}
fn validate_grants(
    permissions: &BTreeSet<Permission>,
    hosts: &BTreeSet<HostPattern>,
    approve_broad: bool,
) -> Result<(), Error> {
    if permissions.iter().any(|p| !p.grant_supported()) {
        return Err(Error::UnsupportedPermission);
    }
    if !approve_broad && hosts.iter().any(HostPattern::is_broad) {
        return Err(Error::BroadHostApprovalRequired);
    }
    Ok(())
}
