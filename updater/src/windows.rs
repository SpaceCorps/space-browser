use crate::{Error, Release, Result, SETUP_MAX, digest};
use semver::Version;
use std::{
    ffi::{CStr, OsStr, c_void},
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    mem::{size_of, zeroed},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    process::Command,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    Security::{Cryptography::*, WinTrust::*},
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_SHARE_READ,
        GetFileInformationByHandle,
    },
    System::Com::CoTaskMemFree,
    System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY, RegGetValueW},
    UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath},
};
const PUBLISHER: &str =
    "CN=SpaceCorps Technology AB, O=SpaceCorps Technology AB, L=Upplands V\u{00e4}sby, C=SE";
const REG: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\SpaceCorps.SpaceBrowser";
fn wide(p: impl AsRef<OsStr>) -> Vec<u16> {
    p.as_ref().encode_wide().chain(Some(0)).collect()
}
fn handle(file: &File) -> HANDLE {
    file.as_raw_handle() as HANDLE
}
fn safe_ancestors(path: &Path) -> Result<()> {
    if !path.is_absolute() {
        return Err(Error::Install);
    }
    for p in path.ancestors() {
        match fs::symlink_metadata(p) {
            Ok(m) => {
                if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
                    || m.file_type().is_symlink()
                {
                    return Err(Error::Install);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(Error::Install),
        }
    }
    Ok(())
}
fn private_dir(path: &Path) -> Result<()> {
    safe_ancestors(path)?;
    let path = wide(path.as_os_str());
    // Protected DACL: owner and SYSTEM only, inherited by files. No API credentials, elevation or custom account.
    let sddl = wide("D:P(A;OICI;FA;;;OW)(A;OICI;FA;;;SY)");
    let mut descriptor = null_mut();
    let ok = unsafe {
        windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(),1,&mut descriptor,null_mut())
    };
    if ok == 0 || descriptor.is_null() {
        return Err(Error::Install);
    }
    let attrs = windows_sys::Win32::Security::SECURITY_ATTRIBUTES {
        nLength: size_of::<windows_sys::Win32::Security::SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    // SAFETY: fresh fixed per-user staging path and allocated self-relative descriptor, freed immediately after call.
    let created =
        unsafe { windows_sys::Win32::Storage::FileSystem::CreateDirectoryW(path.as_ptr(), &attrs) };
    unsafe { windows_sys::Win32::Foundation::LocalFree(descriptor) };
    if created == 0 {
        return Err(Error::Install);
    }
    Ok(())
}
fn locked_file(path: &Path) -> Result<File> {
    safe_ancestors(path)?;
    let f = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .map_err(|_| Error::Io)?;
    let m = f.metadata().map_err(|_| Error::Io)?;
    if !m.is_file()
        || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || m.len() == 0
        || m.len() > SETUP_MAX as u64
    {
        return Err(Error::Bounds);
    }
    let mut i: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
    // SAFETY: live file handle and valid writable output structure.
    if unsafe { GetFileInformationByHandle(handle(&f), &mut i) } == 0 || i.nNumberOfLinks != 1 {
        return Err(Error::Install);
    }
    Ok(f)
}
fn contains_oid(attr: &CRYPT_ATTRIBUTES, oid: &[u8]) -> bool {
    if attr.cAttr == 0 || attr.cAttr > 32 || attr.rgAttr.is_null() {
        return false;
    }
    // SAFETY: trust-provider state owns bounded attribute array while WinTrust state is live.
    let attrs = unsafe { std::slice::from_raw_parts(attr.rgAttr, attr.cAttr as usize) };
    attrs.iter().any(|a| {
        !a.pszObjId.is_null()
            && a.cValue > 0
            && unsafe { CStr::from_ptr(a.pszObjId.cast()).to_bytes() } == oid
    })
}
fn usage(cert: *const CERT_CONTEXT, oid: &[u8]) -> bool {
    if cert.is_null() {
        return false;
    }
    let mut len = 0u32;
    // SAFETY: WinTrust provider returned live cert context; query size, then use aligned bounded buffer.
    if unsafe {
        CertGetEnhancedKeyUsage(
            cert,
            CERT_FIND_EXT_ONLY_ENHKEY_USAGE_FLAG,
            null_mut(),
            &mut len,
        )
    } == 0
        || len == 0
        || len > 16 * 1024
    {
        return false;
    }
    let mut b = vec![0usize; (len as usize).div_ceil(size_of::<usize>())];
    let u = b.as_mut_ptr().cast::<CTL_USAGE>();
    if unsafe { CertGetEnhancedKeyUsage(cert, CERT_FIND_EXT_ONLY_ENHKEY_USAGE_FLAG, u, &mut len) }
        == 0
    {
        return false;
    }
    let u = unsafe { &*u };
    if u.cUsageIdentifier == 0 || u.cUsageIdentifier > 32 || u.rgpszUsageIdentifier.is_null() {
        return false;
    }
    unsafe { std::slice::from_raw_parts(u.rgpszUsageIdentifier, u.cUsageIdentifier as usize) }
        .iter()
        .any(|p| !p.is_null() && unsafe { CStr::from_ptr((*p).cast()).to_bytes() } == oid)
}
fn subject_matches(cert: *const CERT_CONTEXT) -> bool {
    if cert.is_null() {
        return false;
    }
    // SAFETY: live selected provider leaf cert; encode approved known exact distinguished name and compare DER canonical name.
    let info = unsafe { (*cert).pCertInfo };
    if info.is_null() {
        return false;
    }
    let name = wide(PUBLISHER);
    let mut len = 0u32;
    let flags = CERT_X500_NAME_STR | CERT_NAME_STR_REVERSE_FLAG;
    if unsafe {
        CertStrToNameW(
            X509_ASN_ENCODING,
            name.as_ptr(),
            flags,
            null(),
            null_mut(),
            &mut len,
            null_mut(),
        )
    } == 0
        || len == 0
        || len > 4096
    {
        return false;
    }
    let mut b = vec![0u8; len as usize];
    if unsafe {
        CertStrToNameW(
            X509_ASN_ENCODING,
            name.as_ptr(),
            flags,
            null(),
            b.as_mut_ptr(),
            &mut len,
            null_mut(),
        )
    } == 0
    {
        return false;
    }
    let expected = CRYPT_INTEGER_BLOB {
        cbData: len,
        pbData: b.as_mut_ptr(),
    };
    unsafe { CertCompareCertificateName(X509_ASN_ENCODING, &(*info).Subject, &expected) != 0 }
}
fn verified_signer(s: *mut CRYPT_PROVIDER_SGNR) -> Option<*const CERT_CONTEXT> {
    if s.is_null() {
        return None;
    }
    // SAFETY: live WinTrust state owns the selected signer and chain.
    let s = unsafe { &*s };
    if s.dwError != 0
        || s.csCertChain == 0
        || s.csCertChain > 16
        || s.pasCertChain.is_null()
        || s.pChainContext.is_null()
    {
        return None;
    }
    let cert = unsafe { &*s.pasCertChain };
    if cert.pCert.is_null() || cert.fTestCert != 0 || cert.fSelfSigned != 0 || cert.dwError != 0 {
        return None;
    }
    Some(cert.pCert)
}
fn verify_trust(path: &Path, file: &File) -> Result<()> {
    let path = wide(path.as_os_str());
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        hFile: handle(file),
        pgKnownSubject: null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: initialized WinTrust structures and held no-write/delete handle remain alive until CLOSE.
    let status = unsafe {
        WinVerifyTrust(
            null_mut(),
            &mut action,
            (&mut data as *mut WINTRUST_DATA).cast::<c_void>(),
        )
    };
    let result = (|| -> Result<()> {
        if status != 0 || data.hWVTStateData.is_null() {
            return Err(Error::Trust(status));
        }
        let provider = unsafe { WTHelperProvDataFromStateData(data.hWVTStateData) };
        if provider.is_null() {
            return Err(Error::Signature);
        }
        let sig = unsafe { WTHelperGetProvSignerFromChain(provider, 0, 0, 0) };
        let cert = verified_signer(sig).ok_or(Error::Trust(0))?;
        if !subject_matches(cert) || !usage(cert, b"1.3.6.1.5.5.7.3.3") {
            return Err(Error::Publisher);
        }
        // Require the actual RFC3161 timestamp attribute and a successfully verified countersigner.
        let s = unsafe { &*sig };
        if s.psSigner.is_null()
            || !contains_oid(
                unsafe { &(*s.psSigner).UnauthAttrs },
                b"1.3.6.1.4.1.311.3.3.1",
            )
            || s.csCounterSigners == 0
            || s.csCounterSigners > 8
        {
            return Err(Error::Timestamp);
        }
        let trusted = (0..s.csCounterSigners).any(|i| {
            let c = unsafe { WTHelperGetProvSignerFromChain(provider, 0, 1, i) };
            verified_signer(c).is_some_and(|cert| usage(cert, b"1.3.6.1.5.5.7.3.8"))
        });
        if !trusted {
            return Err(Error::Timestamp);
        }
        Ok(())
    })();
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        WinVerifyTrust(
            null_mut(),
            &mut action,
            (&mut data as *mut WINTRUST_DATA).cast::<c_void>(),
        )
    };
    result
}
fn verify_pe32(file: &mut File) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    file.take(SETUP_MAX as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| Error::Io)?;
    if data.len() < 256 || data.len() > SETUP_MAX || &data[..2] != b"MZ" {
        return Err(Error::Signature);
    }
    let pe = u32::from_le_bytes(data[60..64].try_into().unwrap()) as usize;
    if pe < 64
        || pe.checked_add(26).is_none_or(|n| n > data.len())
        || &data[pe..pe + 4] != b"PE\0\0"
        || u16::from_le_bytes(data[pe + 4..pe + 6].try_into().unwrap()) != 0x14c
        || u16::from_le_bytes(data[pe + 24..pe + 26].try_into().unwrap()) != 0x10b
    {
        return Err(Error::Signature);
    }
    Ok(data)
}
pub fn verify_setup(path: &Path, version: &Version, expected: &[u8; 32]) -> Result<()> {
    let mut f = locked_file(path)?;
    let bytes = verify_pe32(&mut f)?;
    f.seek(SeekFrom::Start(0)).map_err(|_| Error::Io)?;
    if &digest(&bytes) != expected {
        return Err(Error::Integrity);
    }
    verify_trust(path, &f)?;
    crate::pe_resource::validate_setup_metadata(&bytes, version).map_err(|_| Error::Metadata)
}
fn local_appdata() -> Result<PathBuf> {
    let mut ptr = null_mut();
    // SAFETY: Windows allocates a null-terminated known-folder path, freed by COM allocator.
    if unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, null_mut(), &mut ptr) } < 0
        || ptr.is_null()
    {
        return Err(Error::Install);
    }
    let result = (|| {
        let mut n = 0;
        while n < 32768 && unsafe { *ptr.add(n) } != 0 {
            n += 1
        }
        if n == 32768 {
            return Err(Error::Install);
        }
        Ok(PathBuf::from(
            String::from_utf16(unsafe { std::slice::from_raw_parts(ptr, n) })
                .map_err(|_| Error::Install)?,
        ))
    })();
    unsafe { CoTaskMemFree(ptr.cast()) };
    result
}
fn reg(name: &str) -> Result<String> {
    let key = wide(REG);
    let name = wide(name);
    let mut bytes = 0u32;
    let flags = RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY;
    // SAFETY: bounded UTF16 registry value size, no credentials or other keys.
    if unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            flags,
            null_mut(),
            null_mut(),
            &mut bytes,
        )
    } != 0
        || bytes == 0
        || bytes > 8192
        || bytes % 2 != 0
    {
        return Err(Error::Install);
    }
    let mut b = vec![0u16; bytes as usize / 2];
    if unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            flags,
            null_mut(),
            b.as_mut_ptr().cast(),
            &mut bytes,
        )
    } != 0
    {
        return Err(Error::Install);
    }
    String::from_utf16(b.strip_suffix(&[0]).ok_or(Error::Install)?).map_err(|_| Error::Install)
}
/// Every normal installed window holds a shared read handle for its lifetime.
/// Installer takes an exclusive handle on the same per-user file before staging/swap;
/// another running browser therefore prevents replacement, without killing it.
pub fn running_lock() -> Result<Option<File>> {
    let local = local_appdata()?;
    let expected = local
        .join("Programs")
        .join("Space Browser")
        .join("space-browser.exe");
    let current = std::env::current_exe().map_err(|_| Error::Install)?;
    if current != expected && fs::canonicalize(&current).ok() != fs::canonicalize(&expected).ok() {
        return Ok(None);
    }
    safe_ancestors(&expected)?;
    let dir = local
        .join("SpaceCorps")
        .join("SpaceBrowser")
        .join("updates");
    safe_ancestors(&dir)?;
    fs::create_dir_all(&dir).map_err(|_| Error::Io)?;
    safe_ancestors(&dir)?;
    let path = dir.join("running.lock");
    safe_ancestors(&path)?;
    // CreateNew only; if another instance already created it, open it read-only below.
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)
    {
        Ok(f) => drop(f),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(Error::Install),
    }
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)
        .map_err(|_| Error::Install)?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
    if unsafe { GetFileInformationByHandle(handle(&file), &mut info) } == 0
        || info.nNumberOfLinks != 1
        || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
    {
        return Err(Error::Install);
    }
    Ok(Some(file))
}
#[derive(Clone, Debug)]
pub struct Installed {
    root: PathBuf,
    state: PathBuf,
    current: Version,
}
impl Installed {
    pub fn detect(version: &Version) -> Result<Self> {
        let local = local_appdata()?;
        let root = local.join("Programs").join("Space Browser");
        let exe = root.join("space-browser.exe");
        safe_ancestors(&exe)?;
        let current = std::env::current_exe().map_err(|_| Error::Install)?;
        if fs::canonicalize(&current).map_err(|_| Error::Install)?
            != fs::canonicalize(&exe).map_err(|_| Error::Install)?
            || reg("InstallLocation")? != root.to_string_lossy()
            || reg("Publisher")? != "SpaceCorps"
            || reg("DisplayName")? != "Space Browser Developer Preview"
            || reg("DisplayVersion")? != version.to_string()
            || reg("DisplayIcon")? != exe.to_string_lossy()
            || reg("UninstallString")? != format!("\"{}\"", root.join("uninstall.exe").display())
        {
            return Err(Error::Install);
        }
        // Current executable must itself be the trusted organization binary. Portable/dev paths never apply updates.
        verify_trust(&exe, &locked_file(&exe)?)?;
        let state = local
            .join("SpaceCorps")
            .join("SpaceBrowser")
            .join("updates");
        safe_ancestors(&state)?;
        fs::create_dir_all(&state).map_err(|_| Error::Io)?;
        safe_ancestors(&state)?;
        Ok(Self {
            root,
            state,
            current: version.clone(),
        })
    }
    pub fn enabled(&self) -> bool {
        let path = self.state.join("enabled");
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
            Ok(_) => self.read_setting("enabled").as_deref() == Some("1"),
            Err(_) => false,
        }
    }
    pub fn set_enabled(&self, value: bool) -> Result<()> {
        self.write_setting("enabled", if value { "1" } else { "0" })
    }
    pub fn skipped(&self) -> Option<Version> {
        self.read_setting("skip")
            .and_then(|v| Version::parse(&v).ok())
    }
    pub fn skip(&self, v: &Version) -> Result<()> {
        self.write_setting("skip", &v.to_string())
    }
    fn read_setting(&self, name: &str) -> Option<String> {
        let path = self.state.join(name);
        safe_ancestors(&path).ok()?;
        let f = locked_file(&path).ok()?;
        let mut data = String::new();
        f.take(65).read_to_string(&mut data).ok()?;
        (data.len() <= 64).then_some(data)
    }
    fn write_setting(&self, name: &str, value: &str) -> Result<()> {
        let dst = self.state.join(name);
        safe_ancestors(&dst)?;
        if dst.exists() {
            let _ = locked_file(&dst)?;
        }
        let tmp = self
            .state
            .join(format!(".{name}.new-{}", std::process::id()));
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&tmp)
            .map_err(|_| Error::Io)?;
        f.write_all(value.as_bytes()).map_err(|_| Error::Io)?;
        f.sync_all().map_err(|_| Error::Io)?;
        drop(f);
        fs::rename(&tmp, &dst).map_err(|_| Error::Io)
    }
    pub fn stage(&self, release: Release, bytes: &[u8]) -> Result<Pending> {
        release.validate(&self.current, crate::Channel::DeveloperPreview)?;
        if Self::detect(&self.current)?.root != self.root {
            return Err(Error::Install);
        }
        if !self.enabled()
            || bytes.len() != release.setup.size
            || digest(bytes) != release.setup.sha256
        {
            return Err(Error::Integrity);
        }
        let dir = self.state.join(format!(
            "pending-{}-{}",
            release.version,
            std::process::id()
        ));
        safe_ancestors(&dir)?;
        private_dir(&dir)?;
        safe_ancestors(&dir)?;
        let p = dir.join(&release.setup.name);
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&p)
            .map_err(|_| Error::Io)?;
        f.write_all(bytes).map_err(|_| Error::Io)?;
        f.sync_all().map_err(|_| Error::Io)?;
        drop(f);
        if let Err(e) = verify_setup(&p, &release.version, &release.setup.sha256) {
            if safe_ancestors(&p).is_ok() {
                let _ = fs::remove_file(&p);
                let _ = fs::remove_dir(&dir);
            }
            return Err(e);
        }
        Ok(Pending {
            release,
            path: p,
            installed: self.clone(),
        })
    }
}
pub fn ask(text: &str) -> i32 {
    let title = wide("Space Browser updates");
    let text = wide(text);
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
            null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            windows_sys::Win32::UI::WindowsAndMessaging::MB_YESNOCANCEL
                | windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONINFORMATION
                | windows_sys::Win32::UI::WindowsAndMessaging::MB_TASKMODAL,
        )
    }
}
pub fn notice(text: &str) {
    let title = wide("Space Browser updates");
    let text = wide(text);
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
            null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            windows_sys::Win32::UI::WindowsAndMessaging::MB_OK
                | windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONINFORMATION,
        )
    };
}
pub struct Pending {
    pub release: Release,
    path: PathBuf,
    installed: Installed,
}
impl Pending {
    pub fn discard(self) {
        if safe_ancestors(&self.path).is_ok() {
            if let Ok(mut f) = locked_file(&self.path) {
                if let Ok(bytes) = verify_pe32(&mut f) {
                    drop(f);
                    if digest(&bytes) == self.release.setup.sha256 {
                        let _ = fs::remove_file(&self.path);
                        if let Some(dir) = self.path.parent() {
                            let _ = fs::remove_dir(dir);
                        }
                    }
                }
            }
        }
    }

    pub fn launch_after_exit(self, current: &Version) -> Result<()> {
        if !self.installed.enabled()
            || self.installed.skipped().as_ref() == Some(&self.release.version)
            || self.release.version <= *current
            || Installed::detect(current)?.root != self.installed.root
        {
            return Err(Error::Install);
        }
        let mut f = locked_file(&self.path)?;
        let bytes = verify_pe32(&mut f)?;
        if digest(&bytes) != self.release.setup.sha256 {
            return Err(Error::Integrity);
        }
        f.seek(SeekFrom::Start(0)).map_err(|_| Error::Io)?;
        verify_trust(&self.path, &f)?;
        crate::pe_resource::validate_setup_metadata(&bytes, &self.release.version)
            .map_err(|_| Error::Metadata)?;
        // Keep the read-only, deny-write/delete handle across CreateProcess. No shell, user-supplied path, elevation or arbitrary flags.
        let again = locked_file(&self.path)?;
        let mut a: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
        let mut b: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
        if unsafe { GetFileInformationByHandle(handle(&f), &mut a) } == 0
            || unsafe { GetFileInformationByHandle(handle(&again), &mut b) } == 0
            || (a.dwVolumeSerialNumber, a.nFileIndexHigh, a.nFileIndexLow)
                != (b.dwVolumeSerialNumber, b.nFileIndexHigh, b.nFileIndexLow)
        {
            return Err(Error::Install);
        }
        let system = std::env::var_os("SystemRoot").ok_or(Error::Install)?;
        let temp = std::env::temp_dir();
        safe_ancestors(&temp)?;
        Command::new(&self.path)
            .env_clear()
            .env("SystemRoot", &system)
            .env("WINDIR", &system)
            .env("TEMP", &temp)
            .env("TMP", &temp)
            .args(["/S", &format!("/UPDATEPID={}", std::process::id())])
            .spawn()
            .map_err(|_| Error::Io)?;
        drop(again);
        drop(f);
        Ok(())
    }
}

#[cfg(test)]
mod native_policy_tests {
    use super::*;
    #[test]
    fn protected_stage_directory_is_fresh_and_usable() {
        let path = std::env::temp_dir().join(format!(
            "space-browser-updater-stage-fixture-{}",
            std::process::id()
        ));
        assert!(!path.exists());
        private_dir(&path).unwrap();
        let file = path.join("fixture");
        fs::write(&file, b"test").unwrap();
        assert!(locked_file(&file).is_ok());
        assert!(private_dir(&path).is_err());
        fs::remove_file(file).unwrap();
        fs::remove_dir(path).unwrap();
    }
    #[test]
    fn hardlink_and_portable_ownership_refused() {
        let path = std::env::temp_dir().join(format!(
            "space-browser-updater-hardlink-fixture-{}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        let a = path.join("a");
        let b = path.join("b");
        fs::write(&a, b"test").unwrap();
        fs::hard_link(&a, &b).unwrap();
        assert!(locked_file(&a).is_err());
        fs::remove_file(b).unwrap();
        fs::remove_file(a).unwrap();
        fs::remove_dir(path).unwrap();
        assert!(Installed::detect(&Version::new(0, 1, 1)).is_err());
        assert!(running_lock().unwrap().is_none());
    }
}
