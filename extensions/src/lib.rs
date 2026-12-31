//! Explicit trusted-host registry for bounded unpacked Manifest V3 packages.
//! No remote code, extension downloads, browser API execution or native permission grants.
#![forbid(unsafe_code)]
mod manifest;
mod package;
mod patterns;
mod registry;
pub use manifest::{Action, Background, ContentScript, Manifest, Permission, RunAt};
pub use package::{
    ExtensionId, IdentityKind, InstallPreview, Package, PackageDigest, PackageLimits, PackagePath,
    preview_package,
};
pub use patterns::HostPattern;
pub use registry::{ExtensionKey, InstallApproval, OptionalApproval, Registry, RegistryIdentity};
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    Io,
    UnsafePath,
    Limit(&'static str),
    DuplicateManifest,
    InvalidManifest(&'static str),
    UnsupportedDeclaration(&'static str),
    MissingFile,
    InvalidPattern,
    UnsupportedPattern,
    InvalidId,
    UnsupportedPermission,
    ApprovalMismatch,
    BroadHostApprovalRequired,
    StaleKey,
    IdentityCollision,
    RegistryLimit,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "extension registry: {self:?}")
    }
}
impl std::error::Error for Error {}
#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::{
        collections::BTreeSet,
        fs,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
    };
    static NEXT: AtomicU64 = AtomicU64::new(1);
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "space-browser-original-extension-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
        fn put(&self, path: &str, data: impl AsRef<[u8]>) {
            let p = self.0.join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, data).unwrap()
        }
        fn preview(&self) -> Result<InstallPreview, Error> {
            preview_package(self.path(), PackageLimits::default())
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    const VALID: &str = r#"{"manifest_version":3,"name":"Space Browser original fixture","version":"1.2.3","description":"Local original test extension","permissions":["storage"],"optional_permissions":["alarms"],"host_permissions":["https://example.com/*"],"optional_host_permissions":["https://optional.example.com/*"],"content_scripts":[{"matches":["https://example.com/tools/*"],"exclude_matches":["https://example.com/tools/private/*"],"js":["scripts/content.js"],"css":["styles/content.css"],"run_at":"document_start","world":"ISOLATED"}],"background":{"service_worker":"worker.js","type":"module"},"action":{"default_title":"Space Fixture","default_popup":"popup.html","default_icon":{"16":"icons/icon.png"}},"content_security_policy":{"extension_pages":"script-src 'self'; object-src 'none';"}}"#;
    fn full() -> Fixture {
        let f = Fixture::new();
        f.put("manifest.json", VALID);
        f.put("scripts/content.js", b"globalThis.fixture = 'content';");
        f.put("styles/content.css", b"body { color: red; }");
        f.put("worker.js", b"globalThis.fixture = 'worker';");
        f.put("popup.html", b"<!doctype html><p>Original popup</p>");
        f.put(
            "icons/icon.png",
            include_bytes!("../../raster/fixtures/rgba.png"),
        );
        f.put("README.txt", b"Not a declared executable asset");
        f
    }
    fn approval(p: &InstallPreview) -> InstallApproval {
        InstallApproval {
            id: p.id().clone(),
            digest: p.digest(),
            required_permissions: p.manifest().permissions().clone(),
            required_hosts: p.manifest().required_hosts(),
            optional_permissions: BTreeSet::new(),
            optional_hosts: BTreeSet::new(),
            approve_broad_hosts: false,
        }
    }
    #[test]
    fn actual_package_preview_exact_approval_snapshot_and_scoped_content_metadata() {
        let f = full();
        let p = f.preview().unwrap();
        assert_eq!(p.manifest().name(), "Space Browser original fixture");
        assert_eq!(p.id().as_str().len(), 32);
        assert_eq!(ExtensionId::parse(p.id().as_str()).unwrap(), *p.id());
        assert_eq!(p.package().identity_kind(), IdentityKind::LocalRootDerived);
        assert_eq!(p.manifest().content_scripts().len(), 1);
        assert!(p.manifest().background().unwrap().module);
        assert_eq!(
            p.manifest()
                .action()
                .unwrap()
                .default_popup
                .as_ref()
                .unwrap()
                .as_str(),
            "popup.html"
        );
        let id = p.id().clone();
        let digest = p.digest();
        let a = approval(&p);
        f.put("scripts/content.js", b"changed after preview");
        let mut r = Registry::new();
        let key = r.install(p, a).unwrap();
        let package = r.package(&key).unwrap();
        assert_eq!(package.digest(), digest);
        let path = PackagePath::parse("scripts/content.js").unwrap();
        assert_eq!(
            package.file(&path).unwrap(),
            b"globalThis.fixture = 'content';"
        );
        assert!(
            package
                .file(&PackagePath::parse("README.txt").unwrap())
                .is_none()
        );
        assert_eq!(r.current_key(&id), Some(key.clone()));
        assert!(r.has_permission(&key, Permission::Storage));
        assert!(!r.has_permission(&key, Permission::Alarms));
        assert!(r.host_matches(&key, "https://example.com/unrelated"));
        assert_eq!(
            r.content_scripts_for(&key, "https://example.com/tools/page", true)
                .len(),
            1
        );
        assert!(
            r.content_scripts_for(&key, "https://example.com/tools/private/x", true)
                .is_empty()
        );
        assert!(
            r.content_scripts_for(&key, "https://example.com/tools/page", false)
                .is_empty()
        );
        assert!(
            r.content_scripts_for(&key, "https://evil.example.com/tools/page", true)
                .is_empty()
        );
        assert!(
            r.content_scripts_for(&key, "http://127.0.0.1/tools/page", true)
                .is_empty()
        );
        let updated = f.preview().unwrap();
        assert_eq!(updated.id(), &id);
        assert_ne!(updated.digest(), digest);
        let mut wrong = approval(&updated);
        wrong.digest = digest;
        assert!(matches!(
            r.install(updated, wrong),
            Err(Error::ApprovalMismatch)
        ));
        assert!(r.is_current(&key));
        let updated = f.preview().unwrap();
        let a = approval(&updated);
        let epoch = r.installation_epoch(&key).unwrap();
        let new = r.install(updated, a).unwrap();
        assert!(!r.is_current(&key));
        assert!(new.generation() > key.generation());
        assert_eq!(r.installation_epoch(&new), Some(epoch));
        assert_eq!(
            r.package(&new).unwrap().file(&path).unwrap(),
            b"changed after preview"
        );
    }
    #[test]
    fn exact_optional_permission_revoke_epochs_and_cross_registry_key_denial() {
        let f = Fixture::new();
        f.put("manifest.json",r#"{"manifest_version":3,"name":"Optional fixture","version":"1","optional_permissions":["storage","cookies"],"optional_host_permissions":["https://optional.example.com/*"]}"#);
        let p = f.preview().unwrap();
        let a = approval(&p);
        let mut r = Registry::new();
        let key = r.install(p, a).unwrap();
        assert!(!r.has_permission(&key, Permission::Storage));
        let epoch = r.installation_epoch(&key).unwrap();
        let digest = r.package(&key).unwrap().digest();
        let host = HostPattern::parse("https://optional.example.com/*").unwrap();
        let unsupported = OptionalApproval {
            key: key.clone(),
            digest,
            permissions: BTreeSet::from([Permission::Cookies]),
            hosts: BTreeSet::new(),
            approve_broad_hosts: false,
        };
        assert!(matches!(
            r.set_optional(&key, unsupported),
            Err(Error::UnsupportedPermission)
        ));
        let good = OptionalApproval {
            key: key.clone(),
            digest,
            permissions: BTreeSet::from([Permission::Storage]),
            hosts: BTreeSet::from([host.clone()]),
            approve_broad_hosts: false,
        };
        let next = r.set_optional(&key, good).unwrap();
        assert!(!r.is_current(&key));
        assert_eq!(r.installation_epoch(&next), Some(epoch));
        assert!(r.has_permission(&next, Permission::Storage));
        assert!(r.host_matches(&next, "https://optional.example.com/page"));
        let next2 = r.revoke_host(&next, &host).unwrap();
        assert!(!r.host_matches(&next2, "https://optional.example.com/page"));
        assert!(!r.is_current(&next));
        let next3 = r.revoke_permission(&next2, &Permission::Storage).unwrap();
        assert!(!r.has_permission(&next3, Permission::Storage));
        let other_preview = f.preview().unwrap();
        let mut other = Registry::new();
        assert_ne!(r.identity(), other.identity());
        let a = approval(&other_preview);
        let other_key = other.install(other_preview, a).unwrap();
        assert!(!other.is_current(&next3));
        assert!(!r.is_current(&other_key));
        assert_ne!(other.installation_epoch(&other_key), Some(epoch));
        r.uninstall(&next3).unwrap();
        assert!(!r.is_current(&next3));
        assert!(r.current_key(next3.id()).is_none());
        let p = f.preview().unwrap();
        let a = approval(&p);
        let reinstall = r.install(p, a).unwrap();
        assert!(reinstall.generation() > next3.generation());
        assert_ne!(r.installation_epoch(&reinstall), Some(epoch));
    }
    #[test]
    fn broad_host_explicit_approval_and_unsupported_required_apis_denied() {
        let f = Fixture::new();
        f.put("manifest.json",r#"{"manifest_version":3,"name":"Broad fixture","version":"1","host_permissions":["<all_urls>"]}"#);
        let p = f.preview().unwrap();
        let a = approval(&p);
        let mut r = Registry::new();
        assert!(matches!(
            r.install(p, a),
            Err(Error::BroadHostApprovalRequired)
        ));
        let p = f.preview().unwrap();
        let mut a = approval(&p);
        a.approve_broad_hosts = true;
        let key = r.install(p, a).unwrap();
        assert!(r.host_matches(&key, "https://example.com/x"));
        assert!(!r.host_matches(&key, "http://10.0.0.1/private"));
        let f2 = Fixture::new();
        f2.put("manifest.json",r#"{"manifest_version":3,"name":"Denied fixture","version":"1","permissions":["nativeMessaging","cookies","unknownApi"]}"#);
        let p = f2.preview().unwrap();
        assert_eq!(p.manifest().unsupported_required_permissions().len(), 3);
        let a = approval(&p);
        assert!(matches!(r.install(p, a), Err(Error::UnsupportedPermission)));
    }
    #[test]
    fn duplicate_json_malicious_paths_remote_code_and_scope_rejection() {
        for data in [
            r#"{"manifest_version":3,"manifest_version":2,"name":"Bad","version":"1"}"#,
            r#"{"manifest_version":3,"name":"Bad","version":"1","action":{"default_popup":"a.html","default_popup":"b.html"}}"#,
            r#"{"manifest_version":2,"name":"Bad","version":"1"}"#,
            r#"{"manifest_version":3,"name":"Bad","version":"00.1"}"#,
            r#"{"manifest_version":3,"name":"Bad","version":"1","background":{"service_worker":"../outside.js"}}"#,
            r#"{"manifest_version":3,"name":"Bad","version":"1","background":{"service_worker":"https://example.com/code.js"}}"#,
            r#"{"manifest_version":3,"name":"Bad","version":"1","action":{"default_popup":"C:\\private.html"}}"#,
            r#"{"manifest_version":3,"name":"Bad","version":"1","content_scripts":[{"matches":["https://example.com/*"],"js":["a.js"],"world":"MAIN"}]}"#,
            r#"{"manifest_version":3,"name":"Bad","version":"1","content_security_policy":{"extension_pages":"script-src 'self' https://example.com"}}"#,
            r#"{"manifest_version":3,"name":"Bad","version":"1","externally_connectable":{"matches":["https://example.com/*"]}}"#,
        ] {
            let f = Fixture::new();
            f.put("manifest.json", data);
            assert!(f.preview().is_err(), "accepted {data}");
        }
        let f = Fixture::new();
        f.put("manifest.json",r#"{"manifest_version":3,"name":"Missing","version":"1","background":{"service_worker":"missing.js"}}"#);
        assert!(matches!(f.preview(), Err(Error::MissingFile)));
        let f = Fixture::new();
        f.put(
            "manifest.json",
            r#"{"manifest_version":3,"name":"Duplicate","version":"1"}"#,
        );
        f.put("nested/manifest.json", b"{}");
        assert!(matches!(f.preview(), Err(Error::DuplicateManifest)));
        for path in [
            "../x",
            "a/../x",
            "/root/x",
            "a\\b",
            "C:x",
            "a//b",
            "CON.js",
            "a.",
            ".env",
            "https://x/y",
        ] {
            assert!(PackagePath::parse(path).is_err(), "accepted {path}");
        }
    }
    #[test]
    fn genuine_local_snapshot_limits_and_symlink_no_containment_escape() {
        let f = full();
        assert!(matches!(
            preview_package(
                f.path(),
                PackageLimits {
                    files: 2,
                    ..PackageLimits::default()
                }
            ),
            Err(Error::Limit(_))
        ));
        assert!(matches!(
            preview_package(
                f.path(),
                PackageLimits {
                    total_bytes: 32,
                    ..PackageLimits::default()
                }
            ),
            Err(Error::Limit(_))
        ));
        let outside = Fixture::new();
        outside.put("secret.txt", b"must not read");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                outside.path().join("secret.txt"),
                f.path().join("linked.txt"),
            )
            .unwrap();
            assert!(matches!(f.preview(), Err(Error::UnsafePath)));
        }
        #[cfg(windows)]
        {
            if std::os::windows::fs::symlink_file(
                outside.path().join("secret.txt"),
                f.path().join("linked.txt"),
            )
            .is_ok()
            {
                assert!(matches!(f.preview(), Err(Error::UnsafePath)));
            }
        }
    }
    #[test]
    fn declared_public_key_id_not_ownership_and_same_id_impersonation_denied() {
        let mut der = vec![
            0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
        ];
        der.extend_from_slice(&[
            0xd7, 0x5a, 0x98, 0x01, 0x82, 0xb1, 0x0a, 0xb7, 0xd5, 0x4b, 0xfe, 0xd3, 0xc9, 0x64,
            0x07, 0x3a, 0x0e, 0xe1, 0x72, 0xf3, 0xda, 0xa6, 0x23, 0x25, 0xaf, 0x02, 0x1a, 0x68,
            0xf7, 0x07, 0x51, 0x1a,
        ]);
        let public_key = STANDARD.encode(der);
        let json = format!(
            r#"{{"manifest_version":3,"name":"Key fixture","version":"1","key":"{public_key}"}}"#
        );
        let a = Fixture::new();
        let b = Fixture::new();
        a.put("manifest.json", &json);
        b.put("manifest.json", &json);
        let first = a.preview().unwrap();
        let second = b.preview().unwrap();
        assert_eq!(first.id(), second.id());
        assert_eq!(
            first.package().identity_kind(),
            IdentityKind::DeclaredKeyUnverified
        );
        let mut r = Registry::new();
        let approve = approval(&first);
        let key = r.install(first, approve).unwrap();
        let approve = approval(&second);
        assert!(matches!(
            r.install(second, approve),
            Err(Error::IdentityCollision)
        ));
        r.uninstall(&key).unwrap();
        let second = b.preview().unwrap();
        let approve = approval(&second);
        assert!(matches!(
            r.install(second, approve),
            Err(Error::IdentityCollision)
        ));
    }
}
