//! Windows shows an app's notifications only to apps with a *package
//! identity*. A tiny signed package (package\moonisland.msix, in this exe)
//! gives moonisland.exe one while it stays in its own folder. Windows takes
//! the package once its certificate is trusted on this PC: the one thing
//! that asks for an administrator.
//!
//! Which package a program belongs to stands in its manifest. Windows ends
//! every program of a package when that is taken away, so the setup must not
//! belong to it: as built, the manifest names a package that doesn't exist,
//! and only the copy that is installed gets the real name.

use crate::i18n::trf;
use std::path::Path;

use windows::ApplicationModel::Package;
use windows::Foundation::Uri;
use windows::Management::Deployment::{AddPackageOptions, PackageManager};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Security::Cryptography::{
    CERT_CONTEXT, CERT_FIND_EXISTING, CERT_FIND_SUBJECT_STR_W, CERT_OPEN_STORE_FLAGS, CERT_STORE_ADD_REPLACE_EXISTING, CERT_STORE_OPEN_EXISTING_FLAG, CERT_STORE_PROV_SYSTEM_W,
    CERT_STORE_READONLY_FLAG, CERT_SYSTEM_STORE_LOCAL_MACHINE, CertAddEncodedCertificateToStore, CertCloseStore, CertOpenStore, CertCreateCertificateContext, CertDeleteCertificateFromStore,
    CertDuplicateCertificateContext, CertFindCertificateInStore, CertFreeCertificateContext, HCERTSTORE, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::core::{Error, HRESULT, HSTRING, PCWSTR, Result, w};

use crate::log;

const PACKAGE: &[u8] = include_bytes!("../../package/moonisland.msix");
const CERTIFICATE: &[u8] = include_bytes!("../../package/moonisland.cer");
/// As in package\content\AppxManifest.xml.
const NAME: &str = "MoonIsland.Personal";
const PUBLISHER: &str = "CN=MoonIsland Dev";
const VERSION: (u16, u16, u16, u16) = (1, 0, 2, 0);
/// Part of the certificate's subject.
const SUBJECT: PCWSTR = w!("MoonIsland Dev");

/// In front of the name in the manifest, and the two ends it can have.
const NAMED: &[u8] = b"packageName=\"MoonIsland.";
const APP: &[u8; 8] = b"Personal";
const SETUP: &[u8; 8] = b"SetupApp";

/// `program` as one of the package (`app`), or as a setup.
pub fn belonging(program: &[u8], app: bool) -> std::result::Result<Vec<u8>, String> {
    let name = NAMED.len()..NAMED.len() + APP.len();
    let is_name = |w: &[u8]| w.starts_with(NAMED) && w.ends_with(b"\"") && (w[name.clone()] == *APP || w[name.clone()] == *SETUP);
    let places: Vec<usize> = program.windows(name.end + 1).enumerate().filter(|(_, w)| is_name(w)).map(|(i, _)| i + name.start).collect();
    let &[at] = &places[..] else { return Err(trf("This file isn't whole ({} names)", &[&places.len()])) };
    let mut out = program.to_vec();
    out[at..at + APP.len()].copy_from_slice(if app { APP } else { SETUP });
    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Done,
    /// The administrator's question was answered with No.
    Declined,
    Failed(String),
}

struct Store(HCERTSTORE);

impl Store {
    /// The certificates whose packages this PC takes.
    fn open(write: bool) -> Result<Store> {
        let how = CERT_SYSTEM_STORE_LOCAL_MACHINE | CERT_STORE_OPEN_EXISTING_FLAG.0 | if write { 0 } else { CERT_STORE_READONLY_FLAG.0 };
        let name = w!("TrustedPeople");
        unsafe { CertOpenStore(CERT_STORE_PROV_SYSTEM_W, Default::default(), None, CERT_OPEN_STORE_FLAGS(how), Some(name.as_ptr().cast())) }.map(Store)
    }

    fn has_ours(&self) -> bool {
        unsafe {
            let ours = CertCreateCertificateContext(X509_ASN_ENCODING, CERTIFICATE);
            if ours.is_null() {
                return false;
            }
            let found = CertFindCertificateInStore(self.0, X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, 0, CERT_FIND_EXISTING, Some(ours.cast_const().cast()), None);
            let _ = CertFreeCertificateContext(Some(ours));
            let there = !found.is_null();
            if there {
                let _ = CertFreeCertificateContext(Some(found));
            }
            there
        }
    }

    /// Takes every certificate of MoonIsland's out (earlier ones too).
    fn clear(&self) -> Result<()> {
        unsafe {
            let mut last: Option<*const CERT_CONTEXT> = None;
            loop {
                let found = CertFindCertificateInStore(self.0, X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, 0, CERT_FIND_SUBJECT_STR_W, Some(SUBJECT.as_ptr().cast()), last);
                if found.is_null() {
                    return Ok(());
                }
                // Deleting frees what it is given; the search goes on from `found`.
                CertDeleteCertificateFromStore(CertDuplicateCertificateContext(Some(found)))?;
                last = Some(found);
            }
        }
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = unsafe { CertCloseStore(Some(self.0), 0) };
    }
}

pub fn trusted() -> bool {
    Store::open(false).is_ok_and(|s| s.has_ours())
}

/// As an administrator (`--trust`, `--untrust`): only this very certificate,
/// so nothing else can be slipped in.
pub fn trust(on: bool) -> Result<()> {
    let s = Store::open(true)?;
    s.clear()?;
    if on { unsafe { CertAddEncodedCertificateToStore(Some(s.0), X509_ASN_ENCODING, CERTIFICATE, CERT_STORE_ADD_REPLACE_EXISTING, None) } } else { Ok(()) }
}

/// Runs this exe with `arg` as an administrator, and waits for it.
fn as_admin(arg: &str) -> Outcome {
    let Ok(exe) = std::env::current_exe() else { return Outcome::Failed("no path".into()) };
    let (file, args) = (HSTRING::from(exe.as_path()), HSTRING::from(arg));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        ..Default::default()
    };
    unsafe {
        if let Err(e) = ShellExecuteExW(&mut info) {
            let outcome = if e.code() == ERROR_CANCELLED.to_hresult() { Outcome::Declined } else { Outcome::Failed(e.message().to_string()) };
            log::error(&format!("identity: elevation declined or failed: {outcome:?}"));
            return outcome;
        }
        // Never wait forever: a hidden or declined UAC prompt must not leave
        // the installer stuck, now that the app is already running.
        let wait = WaitForSingleObject(info.hProcess, 90_000);
        if wait != WAIT_OBJECT_0 {
            let timed_out = wait == WAIT_TIMEOUT;
            let _ = CloseHandle(info.hProcess);
            log::error(&format!("identity: elevation {} (wait={wait:?})", if timed_out { "timed out" } else { "failed" }));
            return Outcome::Failed(crate::i18n::tr("Windows didn't take the certificate").into());
        }
        let mut code = 1;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        if code == 0 {
            log::debug("identity: certificate trusted by administrator");
            Outcome::Done
        } else {
            log::error(&format!("identity: certificate trust exited with code {code}"));
            Outcome::Failed(crate::i18n::tr("Windows didn't take the certificate").into())
        }
    }
}

fn registered() -> Vec<Package> {
    if !crate::system::sparse_package() {
        return Vec::new();
    }
    let all = PackageManager::new().and_then(|m| m.FindPackagesByUserSecurityIdNamePublisher(&HSTRING::new(), &NAME.into(), &PUBLISHER.into()));
    all.map(|v| v.into_iter().collect()).unwrap_or_default()
}

/// This package, for the exe in `dir`.
fn is_current(p: &Package, dir: &Path) -> bool {
    let version = p.Id().and_then(|i| i.Version()).map(|v| (v.Major, v.Minor, v.Build, v.Revision));
    let at = p.EffectiveExternalPath().map(|s| s.to_string_lossy());
    version.is_ok_and(|v| v == VERSION) && at.is_ok_and(|a| same_folder(&a, &dir.to_string_lossy()))
}

fn same_folder(a: &str, b: &str) -> bool {
    let plain = |s: &str| s.trim_end_matches('\\').to_lowercase();
    plain(a) == plain(b)
}

fn add(dir: &Path) -> Result<()> {
    for p in registered() {
        let name = p.Id().and_then(|i| i.FullName());
        log::debug(&format!("identity: removing old package {name:?}"));
        if let Ok(name) = name {
            PackageManager::new()?.RemovePackageAsync(&name)?.join()?;
        }
    }
    let file = std::env::temp_dir().join(format!("MoonIsland-{}.msix", std::process::id()));
    std::fs::write(&file, PACKAGE).map_err(|e| Error::new(HRESULT(-1), e.to_string()))?;
    let uri = |p: &Path| Uri::CreateUri(&HSTRING::from(crate::tools::libre::address(p)));
    let done = (|| {
        let external = uri(dir)?;
        log::debug(&format!("identity: external uri = {}", external.ToString()?.to_string_lossy()));
        let how = AddPackageOptions::new()?;
        how.SetExternalLocationUri(&external)?;
        let r = PackageManager::new()?.AddPackageByUriAsync(&uri(&file)?, &how)?.join()?;
        if r.IsRegistered()? { Ok(()) } else { Err(Error::new(r.ExtendedErrorCode()?, r.ErrorText()?.to_string_lossy())) }
    })();
    let _ = std::fs::remove_file(&file);
    done
}

/// Gives the exe in `dir` its identity; it counts from its next start on.
/// `ask`: an administrator may be asked for.
pub fn register(dir: &Path, ask: bool) -> Outcome {
    // Runs on a background installer thread: ensure WinRT activation has COM.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    // Sparse packages need Windows 10 2004 (19041). Older builds still run
    // MoonIsland; notifications fall back to UI Automation there.
    if !crate::system::sparse_package() {
        log::debug(&format!("identity: sparse package unavailable on build {}", crate::system::build()));
        return Outcome::Done;
    }
    let found = registered();
    log::debug(&format!("identity: register dir={} ask={ask} packages={} trusted={}", dir.display(), found.len(), trusted()));
    for p in &found {
        let version = p.Id().and_then(|i| i.Version()).map(|v| (v.Major, v.Minor, v.Build, v.Revision));
        let at = p.EffectiveExternalPath().map(|s| s.to_string_lossy());
        log::debug(&format!("identity: package version={version:?} external={at:?} match={}", is_current(p, dir)));
    }
    if crate::store::STORE || found.iter().any(|p| is_current(p, dir)) {
        // The package is already there, so asking again would only restart
        // into the same permission screen forever. A portable copy or an exe
        // replaced by hand still carries the setup's placeholder name and
        // therefore has no identity: give it ours before the restart.
        belong_here(dir);
        return Outcome::Done;
    }
    if !trusted() {
        match ask.then(|| as_admin(super::TRUST)) {
            Some(Outcome::Done) => {}
            Some(other) => return other,
            None => return Outcome::Declined,
        }
    }
    match add(dir) {
        Ok(()) => {
            log::debug("identity: sparse package registered");
            Outcome::Done
        }
        Err(e) => {
            log::error(&format!("identity: add failed: {e}"));
            Outcome::Failed(e.message().to_string())
        }
    }
}

/// The package is registered, but the running exe may still name the
/// placeholder package (a portable copy, or a file replaced by hand). Give
/// it our name so the next start has the identity the package grants.
/// Windows lets a running exe be renamed; the new file takes its path.
fn belong_here(dir: &Path) {
    if crate::store::STORE || crate::notifications::listener::has_package_identity() {
        return;
    }
    // The installer calls `register` too; never rewrite the setup itself.
    let Ok(exe) = std::env::current_exe() else { return };
    if !exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case("moonisland.exe")) {
        return;
    }
    if !same_folder(&exe.parent().unwrap_or(&exe).to_string_lossy(), &dir.to_string_lossy()) {
        return;
    }
    let Ok(bytes) = std::fs::read(&exe) else { return };
    let Ok(ours) = belonging(&bytes, true) else { return };
    if ours == bytes {
        return;
    }
    let stage = dir.join("moonisland.new");
    let old = dir.join("moonisland.old");
    if std::fs::write(&stage, &ours).is_err() {
        return;
    }
    let _ = std::fs::remove_file(&old);
    if std::fs::rename(&exe, &old).is_err() {
        let _ = std::fs::remove_file(&stage);
        return;
    }
    if std::fs::rename(&stage, &exe).is_err() {
        let _ = std::fs::rename(&old, &exe);
        let _ = std::fs::remove_file(&stage);
        return;
    }
    log::debug("identity: gave the running exe its package name");
}

/// After an update: the package as the new version has it, if there is one.
pub fn refresh(dir: &Path) {
    if !registered().is_empty() {
        register(dir, false);
    }
}

/// Takes it all back. The certificate stays if the administrator says No.
pub fn unregister() {
    if !crate::system::sparse_package() {
        return;
    }
    for p in registered() {
        let gone = p.Id().and_then(|i| i.FullName()).and_then(|n| PackageManager::new()?.RemovePackageAsync(&n)?.join());
        if let Err(e) = gone {
            log::debug(&format!("identity: {e}"));
        }
    }
    if trusted() {
        as_admin(super::UNTRUST);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_package_is_the_one_in_the_manifest() {
        let m = include_str!("../../package/content/AppxManifest.xml");
        let (a, b, c, d) = VERSION;
        assert!(m.contains(&format!("Name=\"{NAME}\" Publisher=\"{PUBLISHER}\" Version=\"{a}.{b}.{c}.{d}\"")));
        // The installed exe's manifest must name the same one.
        let exe = belonging(include_bytes!("../../res/app.manifest"), true).unwrap();
        assert!(String::from_utf8(exe).unwrap().contains(&format!("publisher=\"{PUBLISHER}\" packageName=\"{NAME}\"")));
        assert!(PUBLISHER.ends_with(&unsafe { SUBJECT.to_string() }.unwrap()));
    }

    #[test]
    fn a_program_changes_sides_and_back() {
        let setup = include_bytes!("../../res/app.manifest");
        let app = belonging(setup, true).unwrap();
        assert_ne!(app, setup);
        assert_eq!(belonging(&app, true).unwrap(), app);
        assert_eq!(belonging(&app, false).unwrap(), setup);
        assert!(belonging(b"something else", true).is_err());
        assert!(belonging(&[&app[..], &app[..]].concat(), true).is_err());
    }

    #[test]
    fn folders_are_the_same_whatever_their_case() {
        assert!(same_folder(r"C:\A\MoonIsland\", r"c:\a\moonisland"));
        assert!(!same_folder(r"C:\A\MoonIsland", r"C:\A"));
    }
}
