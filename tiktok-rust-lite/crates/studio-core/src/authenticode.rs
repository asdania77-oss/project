//! Windows Authenticode verification (embedded PE signatures + Windows system catalogs) for
//! staged TikTok LIVE Studio engine binaries (`.exe` / `.dll`).
//!
//! Why MD5 alone is NOT enough:
//! `md5.json` lives inside the exact same NSIS installer archive downloaded from the CDN.
//! Checking MD5 against `md5.json` only detects transport or decompression corruption; an
//! attacker who tampers with the installer archive or compromises a CDN edge can regenerate
//! `md5.json` to match trojanized binaries. Verifying Windows Authenticode signatures against
//! Windows Trusted Root CAs and a publisher allowlist establishes cryptographic authenticity of
//! every `.exe` and `.dll` before any binary is executed or committed into `.runtime`.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Verified Authenticode signer metadata returned on successful cryptographic trust verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthenticodeInfo {
    /// X.500 subject distinguished name (e.g. `CN=TikTok Pte. Ltd., O=TikTok Pte. Ltd., ...`).
    pub subject: String,
    /// Uppercase SHA-1 certificate thumbprint (40 hex chars).
    pub thumbprint: String,
    /// `true` when verified via a Windows system security catalog rather than an embedded PE sig.
    pub via_catalog: bool,
}

/// Trusted publisher markers for staged TikTok LIVE Studio engine & runtime DLLs.
/// Measured against TikTok LIVE Studio 1.41.2 (273 `TikTok Pte. Ltd.` embedded + 4 `Microsoft
/// Windows` VC++/CRT catalog-signed DLLs).
const TRUSTED_ENGINE_SIGNER_TOKENS: &[&str] = &[
    "tiktok pte. ltd.",
    "bytedance",
    "microsoft corporation",
    "microsoft windows",
];

/// Returns `true` if the verified Authenticode certificate subject belongs to an allowlisted
/// publisher for the TikTok LIVE Studio engine runtime.
pub fn is_trusted_engine_signer(subject: &str) -> bool {
    let lower = subject.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    TRUSTED_ENGINE_SIGNER_TOKENS
        .iter()
        .any(|tok| lower.contains(tok))
}

/// Returns `true` when a path has a Windows PE binary extension (`.exe` or `.dll`) that must
/// pass Authenticode verification before execution or staging commit.
pub fn is_authenticode_target_binary(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("dll"))
}

/// Verifies Windows Authenticode signatures for every `.exe` and `.dll` recursively inside
/// `staging_dir` (fail-closed: aborts on the first unsigned, tampered, or untrusted binary).
pub fn verify_staged_directory_authenticode(
    staging_dir: &Path,
    require_trusted_engine_signer: bool,
    cancel: &AtomicBool,
) -> Result<usize, String> {
    let mut binaries = Vec::new();
    collect_pe_binaries_recursive(staging_dir, &mut binaries)?;
    if binaries.is_empty() {
        return Err(format!(
            "Authenticode verification failed: no .exe/.dll binaries found in {}",
            staging_dir.display()
        ));
    }
    for bin_path in &binaries {
        if cancel.load(Ordering::SeqCst) {
            return Err("Download cancelled".into());
        }
        let info = verify_file_authenticode(bin_path).map_err(|e| {
            let rel = bin_path
                .strip_prefix(staging_dir)
                .unwrap_or(bin_path)
                .display();
            format!("Authenticode check failed for '{rel}': {e}")
        })?;
        if require_trusted_engine_signer && !is_trusted_engine_signer(&info.subject) {
            let rel = bin_path
                .strip_prefix(staging_dir)
                .unwrap_or(bin_path)
                .display();
            return Err(format!(
                "Authenticode check rejected untrusted publisher for '{rel}': '{}'",
                info.subject
            ));
        }
    }
    Ok(binaries.len())
}

fn collect_pe_binaries_recursive(
    dir: &Path,
    out: &mut Vec<std::path::PathBuf>,
) -> Result<(), String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("Failed reading staging directory {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed inspecting staging entry: {e}"))?;
        let p = entry.path();
        let meta = std::fs::symlink_metadata(&p)
            .map_err(|e| format!("Failed reading metadata for {}: {e}", p.display()))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_pe_binaries_recursive(&p, out)?;
        } else if meta.is_file() && is_authenticode_target_binary(&p) {
            out.push(p);
        }
    }
    Ok(())
}

/// Verifies a single PE file's Windows Authenticode signature (trying embedded Authenticode first,
/// then Windows system catalogs) and returns its verified leaf certificate subject & thumbprint.
#[cfg(target_os = "windows")]
pub fn verify_file_authenticode(path: &Path) -> Result<AuthenticodeInfo, String> {
    win32::verify_file_authenticode_win32(path)
}

#[cfg(not(target_os = "windows"))]
pub fn verify_file_authenticode(_path: &Path) -> Result<AuthenticodeInfo, String> {
    Err("Windows Authenticode verification is only available on Windows".into())
}

#[cfg(target_os = "windows")]
mod win32 {
    use super::AuthenticodeInfo;
    use crate::win32_util::{wide_null_path, wide_null_str};
    use std::ffi::c_void;
    use std::fs::File;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    const TRUST_E_NOSIGNATURE: i32 = 0x800B_0100u32 as i32;
    const WTD_UI_NONE: u32 = 2;
    const WTD_REVOKE_NONE: u32 = 0;
    const WTD_CHOICE_FILE: u32 = 1;
    const WTD_CHOICE_CATALOG: u32 = 2;
    const WTD_STATEACTION_VERIFY: u32 = 1;
    const WTD_STATEACTION_CLOSE: u32 = 2;
    const WTD_REVOCATION_CHECK_NONE: u32 = 0x0000_0010;
    const CERT_NAME_RDN_TYPE: u32 = 2;
    const CERT_X500_NAME_STR: u32 = 3;
    const CERT_SHA1_HASH_PROP_ID: u32 = 3;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const WINTRUST_ACTION_GENERIC_VERIFY_V2: Guid = Guid {
        data1: 0x00AA_C56B,
        data2: 0xCD44,
        data3: 0x11D0,
        data4: [0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE],
    };

    const DRIVER_ACTION_VERIFY: Guid = Guid {
        data1: 0xF750_E6C3,
        data2: 0x38EE,
        data3: 0x11D1,
        data4: [0x85, 0xE5, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE],
    };

    #[repr(C)]
    struct WinTrustFileInfo {
        cb_struct: u32,
        pcwsz_file_path: *const u16,
        h_file: *mut c_void,
        pg_known_subject: *mut Guid,
    }

    #[repr(C)]
    struct WinTrustCatalogInfo {
        cb_struct: u32,
        dw_catalog_version: u32,
        pcwsz_catalog_file_path: *const u16,
        pcwsz_member_tag: *const u16,
        pcwsz_member_file_path: *const u16,
        h_member_file: *mut c_void,
        pb_calculated_file_hash: *mut u8,
        cb_calculated_file_hash: u32,
        pc_catalog_context: *mut c_void,
        h_cat_admin: isize,
    }

    #[repr(C)]
    struct WinTrustData {
        cb_struct: u32,
        p_policy_callback_data: *mut c_void,
        p_sip_client_data: *mut c_void,
        dw_ui_choice: u32,
        fdw_revocation_checks: u32,
        dw_union_choice: u32,
        p_choice: *mut c_void,
        dw_state_action: u32,
        h_wvt_state_data: *mut c_void,
        pwsz_url_reference: *mut u16,
        dw_prov_flags: u32,
        dw_ui_context: u32,
        p_signature_settings: *mut c_void,
    }

    #[repr(C)]
    struct CryptProviderCert {
        cb_struct: u32,
        p_cert: *const c_void,
        f_commercial: i32,
        f_trusted_root: i32,
        f_self_signed: i32,
        f_test_cert: i32,
        dw_revoked_reason: u32,
        dw_confidence: u32,
        dw_error: u32,
        p_trust_list_context: *mut c_void,
        f_trust_list_signer_cert: i32,
        p_ctl_context: *mut c_void,
        dw_ctl_error: u32,
        f_is_cyclic: i32,
        p_chain_element: *mut c_void,
    }

    #[repr(C)]
    struct CatalogInfo {
        cb_struct: u32,
        wsz_catalog_file: [u16; 260],
    }

    #[link(name = "wintrust")]
    unsafe extern "system" {
        fn WinVerifyTrust(
            hwnd: *mut c_void,
            pg_action_id: *mut Guid,
            p_wvt_data: *mut c_void,
        ) -> i32;
        fn WTHelperProvDataFromStateData(h_state_data: *mut c_void) -> *mut c_void;
        fn WTHelperGetProvSignerFromChain(
            p_prov_data: *mut c_void,
            idx_signer: u32,
            f_counter_signer: i32,
            idx_counter_signer: u32,
        ) -> *mut c_void;
        fn WTHelperGetProvCertFromChain(
            p_sgnr: *mut c_void,
            idx_cert: u32,
        ) -> *mut CryptProviderCert;
        fn CryptCATAdminAcquireContext2(
            ph_cat_admin: *mut isize,
            pg_subsystem: *const Guid,
            pwsz_hash_algorithm: *const u16,
            p_strong_hash_policy: *const c_void,
            dw_flags: u32,
        ) -> i32;
        fn CryptCATAdminCalcHashFromFileHandle2(
            h_cat_admin: isize,
            h_file: *mut c_void,
            pcb_hash: *mut u32,
            pb_hash: *mut u8,
            dw_flags: u32,
        ) -> i32;
        fn CryptCATAdminEnumCatalogFromHash(
            h_cat_admin: isize,
            pb_hash: *const u8,
            cb_hash: u32,
            dw_flags: u32,
            ph_prev_cat_info: *mut isize,
        ) -> isize;
        fn CryptCATCatalogInfoFromContext(
            h_cat_info: isize,
            ps_cat_info: *mut CatalogInfo,
            dw_flags: u32,
        ) -> i32;
        fn CryptCATAdminReleaseCatalogContext(
            h_cat_admin: isize,
            h_cat_info: isize,
            dw_flags: u32,
        ) -> i32;
        fn CryptCATAdminReleaseContext(h_cat_admin: isize, dw_flags: u32) -> i32;
    }

    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CertGetNameStringW(
            p_cert_context: *const c_void,
            dw_type: u32,
            dw_flags: u32,
            pv_type_para: *const c_void,
            psz_name_string: *mut u16,
            cch_name_string: u32,
        ) -> u32;
        fn CertGetCertificateContextProperty(
            p_cert_context: *const c_void,
            dw_prop_id: u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }

    struct WvtStateGuard {
        action: Guid,
        data: WinTrustData,
    }

    impl WvtStateGuard {
        fn new(union_choice: u32, p_choice: *mut c_void) -> Self {
            Self {
                action: WINTRUST_ACTION_GENERIC_VERIFY_V2,
                data: WinTrustData {
                    cb_struct: std::mem::size_of::<WinTrustData>() as u32,
                    p_policy_callback_data: std::ptr::null_mut(),
                    p_sip_client_data: std::ptr::null_mut(),
                    dw_ui_choice: WTD_UI_NONE,
                    fdw_revocation_checks: WTD_REVOKE_NONE,
                    dw_union_choice: union_choice,
                    p_choice,
                    dw_state_action: WTD_STATEACTION_VERIFY,
                    h_wvt_state_data: std::ptr::null_mut(),
                    pwsz_url_reference: std::ptr::null_mut(),
                    dw_prov_flags: WTD_REVOCATION_CHECK_NONE,
                    dw_ui_context: 0,
                    p_signature_settings: std::ptr::null_mut(),
                },
            }
        }

        /// Runs `WinVerifyTrust(..., WTD_STATEACTION_VERIFY)` and returns the HRESULT status.
        ///
        /// # Safety
        /// `self.data.p_choice` must point to a valid, live `WinTrustFileInfo` or
        /// `WinTrustCatalogInfo` matching `self.data.dw_union_choice` for the duration of the call.
        unsafe fn verify(&mut self) -> i32 {
            // SAFETY: Caller upholds `p_choice` lifetime/type; `self.action` and `self.data` are
            // valid `#[repr(C)]` structs with `cb_struct` initialized to exact byte size.
            unsafe {
                WinVerifyTrust(
                    (-1isize) as *mut c_void, // INVALID_HANDLE_VALUE => headless, no parent HWND
                    &mut self.action,
                    (&mut self.data as *mut WinTrustData).cast::<c_void>(),
                )
            }
        }

        fn extract_leaf_signer(&self, via_catalog: bool) -> Result<AuthenticodeInfo, String> {
            if self.data.h_wvt_state_data.is_null() {
                return Err("WinVerifyTrust returned null state data".into());
            }
            // SAFETY: `h_wvt_state_data` was populated by a successful `WTD_STATEACTION_VERIFY`
            // call and remains valid until `Drop` calls `WTD_STATEACTION_CLOSE`.
            let prov_data = unsafe { WTHelperProvDataFromStateData(self.data.h_wvt_state_data) };
            if prov_data.is_null() {
                return Err("WTHelperProvDataFromStateData returned null".into());
            }
            // SAFETY: `prov_data` is non-null and owned by the active WVT state handle.
            let signer = unsafe { WTHelperGetProvSignerFromChain(prov_data, 0, 0, 0) };
            if signer.is_null() {
                return Err("Authenticode chain has no primary signer".into());
            }
            // SAFETY: `signer` is non-null and points into the active WVT state data.
            let prov_cert = unsafe { WTHelperGetProvCertFromChain(signer, 0) };
            if prov_cert.is_null() {
                return Err("Authenticode signer has no leaf certificate".into());
            }
            // SAFETY: `prov_cert` is non-null and valid while `h_wvt_state_data` is open.
            let cert_ctx = unsafe { (*prov_cert).p_cert };
            if cert_ctx.is_null() {
                return Err("Authenticode leaf certificate context is null".into());
            }
            let subject = read_cert_subject_x500(cert_ctx)?;
            let thumbprint = read_cert_sha1_thumbprint(cert_ctx)?;
            Ok(AuthenticodeInfo {
                subject,
                thumbprint,
                via_catalog,
            })
        }
    }

    impl Drop for WvtStateGuard {
        fn drop(&mut self) {
            if !self.data.h_wvt_state_data.is_null() {
                self.data.dw_state_action = WTD_STATEACTION_CLOSE;
                // Clear `p_choice` before closing so Windows never dereferences a stack struct
                // that may already be going out of scope.
                self.data.p_choice = std::ptr::null_mut();
                // SAFETY: `h_wvt_state_data` is a live WVT handle allocated by `VERIFY`; calling
                // `CLOSE` once releases all provider state allocations.
                unsafe {
                    let _ = WinVerifyTrust(
                        (-1isize) as *mut c_void,
                        &mut self.action,
                        (&mut self.data as *mut WinTrustData).cast::<c_void>(),
                    );
                }
            }
        }
    }

    struct CatAdminGuard(isize);
    impl Drop for CatAdminGuard {
        fn drop(&mut self) {
            if self.0 != 0 {
                // SAFETY: `self.0` was acquired from `CryptCATAdminAcquireContext2` and is released
                // once on drop.
                unsafe {
                    let _ = CryptCATAdminReleaseContext(self.0, 0);
                }
            }
        }
    }

    struct CatInfoGuard {
        admin: isize,
        info: isize,
    }
    impl Drop for CatInfoGuard {
        fn drop(&mut self) {
            if self.admin != 0 && self.info != 0 {
                // SAFETY: `self.info` was returned by `CryptCATAdminEnumCatalogFromHash` under
                // `self.admin` and is released before `CatAdminGuard` drops.
                unsafe {
                    let _ = CryptCATAdminReleaseCatalogContext(self.admin, self.info, 0);
                }
            }
        }
    }

    fn read_cert_subject_x500(cert_ctx: *const c_void) -> Result<String, String> {
        let format_flags = CERT_X500_NAME_STR;
        // SAFETY: `cert_ctx` is a valid `PCCERT_CONTEXT` borrowed from WVT state; passing a null
        // output buffer queries the required UTF-16 character length including NUL terminator.
        let needed = unsafe {
            CertGetNameStringW(
                cert_ctx,
                CERT_NAME_RDN_TYPE,
                0,
                (&format_flags as *const u32).cast::<c_void>(),
                std::ptr::null_mut(),
                0,
            )
        };
        if needed <= 1 {
            return Err("Failed reading Authenticode certificate subject".into());
        }
        let mut buf = vec![0u16; needed as usize];
        // SAFETY: `buf` has capacity `needed` UTF-16 code units as requested by Windows.
        let written = unsafe {
            CertGetNameStringW(
                cert_ctx,
                CERT_NAME_RDN_TYPE,
                0,
                (&format_flags as *const u32).cast::<c_void>(),
                buf.as_mut_ptr(),
                needed,
            )
        };
        if written <= 1 {
            return Err("Failed copying Authenticode certificate subject".into());
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Ok(String::from_utf16_lossy(&buf[..end]))
    }

    fn read_cert_sha1_thumbprint(cert_ctx: *const c_void) -> Result<String, String> {
        let mut hash = [0u8; 20];
        let mut len = hash.len() as u32;
        // SAFETY: `cert_ctx` is a valid `PCCERT_CONTEXT`; `hash` is a writable 20-byte buffer matching
        // `CERT_SHA1_HASH_PROP_ID`, and `len` carries its exact size.
        let ok = unsafe {
            CertGetCertificateContextProperty(
                cert_ctx,
                CERT_SHA1_HASH_PROP_ID,
                hash.as_mut_ptr().cast::<c_void>(),
                &mut len,
            )
        };
        if ok == 0 || len == 0 || (len as usize) > hash.len() {
            return Err("Failed reading Authenticode certificate SHA-1 thumbprint".into());
        }
        let mut hex = String::with_capacity((len as usize) * 2);
        for &b in &hash[..len as usize] {
            use std::fmt::Write as _;
            let _ = write!(hex, "{b:02X}");
        }
        Ok(hex)
    }

    fn verify_embedded(path_wide: &[u16]) -> Result<AuthenticodeInfo, i32> {
        let mut file_info = WinTrustFileInfo {
            cb_struct: std::mem::size_of::<WinTrustFileInfo>() as u32,
            pcwsz_file_path: path_wide.as_ptr(),
            h_file: std::ptr::null_mut(),
            pg_known_subject: std::ptr::null_mut(),
        };
        let mut guard = WvtStateGuard::new(
            WTD_CHOICE_FILE,
            (&mut file_info as *mut WinTrustFileInfo).cast::<c_void>(),
        );
        // SAFETY: `file_info` and `path_wide` outlive the `verify()` call, and `guard.drop()`
        // clears `p_choice` before calling `WTD_STATEACTION_CLOSE`.
        let status = unsafe { guard.verify() };
        if status != 0 {
            return Err(status);
        }
        guard.extract_leaf_signer(false).map_err(|_| -1)
    }

    fn verify_catalog(path: &Path, path_wide: &[u16]) -> Result<AuthenticodeInfo, String> {
        use std::io::{Seek, SeekFrom};

        let mut file = File::open(path)
            .map_err(|e| format!("Failed opening binary for catalog check: {e}"))?;
        let raw_handle = file.as_raw_handle();

        for alg in ["SHA256", "SHA1"] {
            let _ = file.seek(SeekFrom::Start(0));
            let alg_wide = wide_null_str(alg);
            let mut admin_raw: isize = 0;
            // SAFETY: `admin_raw` is a valid out-pointer, `DRIVER_ACTION_VERIFY` is a valid GUID,
            // and `alg_wide` is NUL-terminated UTF-16.
            let acquired = unsafe {
                CryptCATAdminAcquireContext2(
                    &mut admin_raw,
                    &DRIVER_ACTION_VERIFY,
                    alg_wide.as_ptr(),
                    std::ptr::null(),
                    0,
                )
            };
            if acquired == 0 || admin_raw == 0 {
                continue;
            }
            let admin = CatAdminGuard(admin_raw);

            let mut hash_len: u32 = 0;
            // SAFETY: `admin.0` is an active catalog admin context and `raw_handle` is a valid
            // open file handle owned by `file` for the full scope of this function.
            let _ = unsafe {
                CryptCATAdminCalcHashFromFileHandle2(
                    admin.0,
                    raw_handle,
                    &mut hash_len,
                    std::ptr::null_mut(),
                    0,
                )
            };
            if hash_len == 0 || hash_len > 128 {
                continue;
            }
            let mut hash = vec![0u8; hash_len as usize];
            // SAFETY: `hash` has exact capacity `hash_len` as queried from Windows above.
            let hashed = unsafe {
                CryptCATAdminCalcHashFromFileHandle2(
                    admin.0,
                    raw_handle,
                    &mut hash_len,
                    hash.as_mut_ptr(),
                    0,
                )
            };
            if hashed == 0 || hash_len == 0 {
                continue;
            }
            hash.truncate(hash_len as usize);

            // SAFETY: `hash` is a valid byte slice of length `hash.len()`.
            let cat_raw = unsafe {
                CryptCATAdminEnumCatalogFromHash(
                    admin.0,
                    hash.as_ptr(),
                    hash.len() as u32,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if cat_raw == 0 {
                continue;
            }
            let cat_guard = CatInfoGuard {
                admin: admin.0,
                info: cat_raw,
            };

            let mut cat_info = CatalogInfo {
                cb_struct: std::mem::size_of::<CatalogInfo>() as u32,
                wsz_catalog_file: [0u16; 260],
            };
            // SAFETY: `cat_guard.info` is a valid catalog context and `cat_info.cb_struct` matches
            // the ABI size of `CATALOG_INFO`.
            let got_info =
                unsafe { CryptCATCatalogInfoFromContext(cat_guard.info, &mut cat_info, 0) };
            if got_info == 0 {
                continue;
            }

            let mut tag_str = String::with_capacity(hash.len() * 2);
            for &b in &hash {
                use std::fmt::Write as _;
                let _ = write!(tag_str, "{b:02X}");
            }
            let tag_wide = wide_null_str(&tag_str);

            let mut wvt_cat = WinTrustCatalogInfo {
                cb_struct: std::mem::size_of::<WinTrustCatalogInfo>() as u32,
                dw_catalog_version: 0,
                pcwsz_catalog_file_path: cat_info.wsz_catalog_file.as_ptr(),
                pcwsz_member_tag: tag_wide.as_ptr(),
                pcwsz_member_file_path: path_wide.as_ptr(),
                h_member_file: raw_handle,
                pb_calculated_file_hash: hash.as_mut_ptr(),
                cb_calculated_file_hash: hash.len() as u32,
                pc_catalog_context: std::ptr::null_mut(),
                h_cat_admin: admin.0,
            };
            let mut guard = WvtStateGuard::new(
                WTD_CHOICE_CATALOG,
                (&mut wvt_cat as *mut WinTrustCatalogInfo).cast::<c_void>(),
            );
            // SAFETY: `wvt_cat` and all wide-string / hash / handle fields it references remain
            // live for the entire `verify()` call; `guard.drop()` clears `p_choice` before close.
            let status = unsafe { guard.verify() };
            if status == 0 {
                return guard.extract_leaf_signer(true);
            }
        }
        Err("No valid Windows Authenticode or catalog signature found".into())
    }

    pub(super) fn verify_file_authenticode_win32(path: &Path) -> Result<AuthenticodeInfo, String> {
        if !path.is_file() {
            return Err(format!("Binary not found: {}", path.display()));
        }
        let path_wide = wide_null_path(path);
        match verify_embedded(&path_wide) {
            Ok(info) => Ok(info),
            Err(status) if status == TRUST_E_NOSIGNATURE => verify_catalog(path, &path_wide),
            Err(status) => Err(format!(
                "WinVerifyTrust rejected signature (HRESULT 0x{:08X})",
                status as u32
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusted_engine_signer_allowlist_matches_tiktok_bytedance_microsoft_and_rejects_unknown() {
        assert!(is_trusted_engine_signer(
            "CN=TikTok Pte. Ltd., O=TikTok Pte. Ltd., L=Singapore, C=SG"
        ));
        assert!(is_trusted_engine_signer(
            "CN=ByteDance Pte. Ltd., O=ByteDance Pte. Ltd., C=SG"
        ));
        assert!(is_trusted_engine_signer(
            "CN=Microsoft Windows, O=Microsoft Corporation, L=Redmond, S=Washington, C=US"
        ));
        assert!(!is_trusted_engine_signer("CN=Random Evil Corp, C=XX"));
        assert!(!is_trusted_engine_signer(""));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn win32_authenticode_accepts_signed_windows_binaries_and_rejects_unsigned_or_tampered() {
        let sys_root = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
        let kernel32 = sys_root.join("System32").join("kernel32.dll");
        let info = verify_file_authenticode(&kernel32)
            .expect("Windows system kernel32.dll should verify via Authenticode or catalog");
        assert!(
            is_trusted_engine_signer(&info.subject),
            "unexpected subject: {}",
            info.subject
        );
        assert_eq!(info.thumbprint.len(), 40);

        let tmp = std::env::temp_dir().join(format!(
            "ttl_auth_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // 1. Unsigned bogus DLL must fail closed
        let unsigned_dll = tmp.join("unsigned.dll");
        std::fs::write(&unsigned_dll, b"MZnot-a-signed-pe-binary").unwrap();
        assert!(verify_file_authenticode(&unsigned_dll).is_err());
        assert!(verify_staged_directory_authenticode(&tmp, true, &AtomicBool::new(false)).is_err());
        assert!(
            verify_staged_directory_authenticode(&tmp, true, &AtomicBool::new(true))
                .unwrap_err()
                .contains("cancelled")
        );

        // 2. Tampered copy of a signed Windows binary (flip a byte inside the hashed PE body,
        // NOT trailing certificate-table padding excluded from Authenticode PE hashing) must fail closed.
        let mut tampered_bytes = std::fs::read(&kernel32).unwrap();
        let mid = tampered_bytes.len() / 2;
        tampered_bytes[mid] ^= 0xFF;
        let tampered_dll = tmp.join("tampered.dll");
        std::fs::write(&tampered_dll, &tampered_bytes).unwrap();
        assert!(verify_file_authenticode(&tampered_dll).is_err());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
