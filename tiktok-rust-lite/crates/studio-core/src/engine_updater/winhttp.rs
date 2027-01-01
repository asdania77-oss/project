#[cfg(target_os = "windows")]
pub(crate) mod winhttp_client {
    use crate::win32_util::wide_null_str;
    use std::ffi::c_void;

    type HInternet = *mut c_void;
    type Bool = i32;
    type Dword = u32;

    const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: Dword = 0;
    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: Dword = 4;
    const WINHTTP_FLAG_SECURE: Dword = 0x0080_0000;
    const WINHTTP_ADDREQ_FLAG_ADD: Dword = 0x2000_0000;
    const WINHTTP_ADDREQ_FLAG_REPLACE: Dword = 0x8000_0000;
    const WINHTTP_QUERY_STATUS_CODE: Dword = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: Dword = 0x2000_0000;
    const WINHTTP_QUERY_LOCATION: Dword = 33;
    const WINHTTP_OPTION_DISABLE_FEATURE: Dword = 3;
    const WINHTTP_DISABLE_REDIRECTS: Dword = 128;
    const MAX_REDIRECT_HOPS: usize = 5;

    #[link(name = "winhttp")]
    unsafe extern "system" {
        fn WinHttpOpen(
            psz_agent_w: *const u16,
            dw_access_type: Dword,
            psz_proxy_w: *const u16,
            psz_proxy_bypass_w: *const u16,
            dw_flags: Dword,
        ) -> HInternet;
        fn WinHttpSetTimeouts(
            h_internet: HInternet,
            n_resolve_timeout: i32,
            n_connect_timeout: i32,
            n_send_timeout: i32,
            n_receive_timeout: i32,
        ) -> Bool;
        fn WinHttpSetOption(
            h_internet: HInternet,
            dw_option: Dword,
            lp_buffer: *const c_void,
            dw_buffer_length: Dword,
        ) -> Bool;
        fn WinHttpConnect(
            h_session: HInternet,
            pswz_server_name: *const u16,
            n_server_port: u16,
            dw_reserved: Dword,
        ) -> HInternet;
        fn WinHttpOpenRequest(
            h_connect: HInternet,
            pwsz_verb: *const u16,
            pwsz_object_name: *const u16,
            pwsz_version: *const u16,
            pwsz_referrer: *const u16,
            ppwsz_accept_types: *const *const u16,
            dw_flags: Dword,
        ) -> HInternet;
        fn WinHttpAddRequestHeaders(
            h_request: HInternet,
            lpsz_headers: *const u16,
            dw_headers_length: Dword,
            dw_modifiers: Dword,
        ) -> Bool;
        fn WinHttpSendRequest(
            h_request: HInternet,
            lpsz_headers: *const u16,
            dw_headers_length: Dword,
            lp_optional: *const c_void,
            dw_optional_length: Dword,
            dw_total_length: Dword,
            dw_context: usize,
        ) -> Bool;
        fn WinHttpReceiveResponse(h_request: HInternet, lp_reserved: *mut c_void) -> Bool;
        fn WinHttpQueryHeaders(
            h_request: HInternet,
            dw_info_level: Dword,
            pwsz_name: *const u16,
            lp_buffer: *mut c_void,
            lpdw_buffer_length: *mut Dword,
            lpdw_index: *mut Dword,
        ) -> Bool;
        fn WinHttpQueryDataAvailable(
            h_request: HInternet,
            lpdw_number_of_bytes: *mut Dword,
        ) -> Bool;
        fn WinHttpReadData(
            h_request: HInternet,
            lp_buffer: *mut c_void,
            dw_number_of_bytes_to_read: Dword,
            lpdw_number_of_bytes_read: *mut Dword,
        ) -> Bool;
        fn WinHttpCloseHandle(h_internet: HInternet) -> Bool;
    }

    struct OwnedHandle(HInternet);
    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is a valid non-null WinHTTP handle (`WinHttpOpen`,
                // `WinHttpConnect`, or `WinHttpOpenRequest`) exclusively owned by `OwnedHandle`
                // and closed exactly once on drop in reverse acquisition order.
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn parse_https_url(url: &str) -> Result<(String, u16, String), String> {
        let rest = url
            .trim()
            .strip_prefix("https://")
            .ok_or_else(|| format!("Only HTTPS URLs are supported: {url}"))?;
        let (host_port, path) = match rest.find('/') {
            Some(pos) => (&rest[..pos], &rest[pos..]),
            None => (rest, "/"),
        };
        let (host, port) = match host_port.rsplit_once(':') {
            Some((h, p)) => (
                h.to_string(),
                p.parse::<u16>()
                    .map_err(|_| format!("Invalid port in URL: {url}"))?,
            ),
            None => (host_port.to_string(), 443),
        };
        if host.is_empty() || host.contains('@') || host.contains(char::is_whitespace) {
            return Err(format!("Invalid host in URL: {url}"));
        }
        Ok((host, port, path.to_string()))
    }

    /// Mirrors `ALLOWED_DOWNLOAD_HOST_SUFFIXES` in `engine_updater`: every redirect hop
    /// of a pinned download URL must stay inside the TikTok download domains.
    fn is_allowed_download_redirect_host(host: &str) -> bool {
        let host = host.trim().to_ascii_lowercase();
        crate::engine_updater::ALLOWED_DOWNLOAD_HOST_SUFFIXES
            .iter()
            .any(|suffix| host.ends_with(suffix))
    }

    /// Resolves a 3xx `Location` header into the next absolute HTTPS URL. Only absolute HTTPS
    /// targets and path-relative targets on the same host are accepted, and the resolved host
    /// must be inside the allowed download domains.
    fn follow_redirect_target(
        base_url: &str,
        h_request: HInternet,
        host: &str,
        restrict_to_tiktok_domains: bool,
    ) -> Result<String, String> {
        let mut loc_len: Dword = 0;
        // SAFETY: `WinHttpQueryHeaders` with a null buffer writes the required buffer size in
        // bytes (including the NUL terminator) into `loc_len`.
        let ok = unsafe {
            WinHttpQueryHeaders(
                h_request,
                WINHTTP_QUERY_LOCATION,
                std::ptr::null(),
                std::ptr::null_mut(),
                &mut loc_len,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || loc_len == 0 {
            return Err(format!(
                "Redirect response from {base_url} has no Location header"
            ));
        }
        let mut buf = vec![0u16; (loc_len as usize / 2) + 1];
        let mut buf_len = (buf.len() as Dword) * 2;
        // SAFETY: `buf` is sized from the required length returned above and `buf_len` is its
        // byte size; `WinHttpQueryHeaders` writes at most that many bytes.
        let ok = unsafe {
            WinHttpQueryHeaders(
                h_request,
                WINHTTP_QUERY_LOCATION,
                std::ptr::null(),
                buf.as_mut_ptr().cast::<c_void>(),
                &mut buf_len,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(format!(
                "Failed reading Location header for redirect from {base_url}"
            ));
        }
        let loc = String::from_utf16_lossy(&buf[..(buf_len as usize / 2)])
            .trim_matches('\0')
            .trim()
            .to_string();
        if loc.is_empty() {
            return Err(format!(
                "Redirect response from {base_url} has an empty Location header"
            ));
        }
        let next_url = if loc.to_ascii_lowercase().starts_with("https://") {
            loc
        } else if loc.starts_with('/') {
            format!("https://{host}{loc}")
        } else {
            return Err(format!(
                "Download redirect target must be an HTTPS URL or a path-relative Location: {loc}"
            ));
        };
        let (next_host, _, _) = parse_https_url(&next_url)?;
        if restrict_to_tiktok_domains && !is_allowed_download_redirect_host(&next_host) {
            return Err(format!(
                "Download redirect to a host outside the allowed TikTok domains rejected: {next_host}"
            ));
        }
        Ok(next_url)
    }

    pub fn https_get_bytes(
        url: &str,
        range: Option<(u64, u64)>,
        cancel: Option<&std::sync::atomic::AtomicBool>,
        on_chunk: impl FnMut(usize),
    ) -> Result<(u32, Vec<u8>), String> {
        https_get_bytes_inner(url, range, cancel, on_chunk, None, true)
    }

    /// Downloads a user-supplied HTTPS URL (Extension Hub "install from URL").
    /// Redirects may go to any HTTPS host because the user chose the URL, but
    /// the body is hard-capped at `max_bytes` while streaming.
    pub fn https_get_bytes_user_url(
        url: &str,
        max_bytes: usize,
        cancel: Option<&std::sync::atomic::AtomicBool>,
        on_chunk: impl FnMut(usize),
    ) -> Result<(u32, Vec<u8>), String> {
        https_get_bytes_inner(url, None, cancel, on_chunk, Some(max_bytes), false)
    }

    fn https_get_bytes_inner(
        url: &str,
        range: Option<(u64, u64)>,
        cancel: Option<&std::sync::atomic::AtomicBool>,
        on_chunk: impl FnMut(usize),
        max_bytes: Option<usize>,
        restrict_redirects: bool,
    ) -> Result<(u32, Vec<u8>), String> {
        let ua = wide_null_str("TikTok LIVE Studio/1.41.2");
        // SAFETY: `ua` is a valid NUL-terminated UTF-16 string; null proxy strings are permitted
        // by `WinHttpOpen` for `AUTOMATIC_PROXY`/`DEFAULT_PROXY`; returned handle is checked for
        // null before `WinHttpSetTimeouts` and wrapped in `OwnedHandle`.
        let session = unsafe {
            let mut h = WinHttpOpen(
                ua.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                std::ptr::null(),
                std::ptr::null(),
                0,
            );
            if h.is_null() {
                h = WinHttpOpen(
                    ua.as_ptr(),
                    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                );
            }
            if h.is_null() {
                return Err("WinHttpOpen failed".into());
            }
            let _ = WinHttpSetTimeouts(h, 15_000, 15_000, 20_000, 60_000);
            OwnedHandle(h)
        };

        request_once(
            &session,
            url,
            range,
            cancel,
            on_chunk,
            MAX_REDIRECT_HOPS,
            max_bytes,
            restrict_redirects,
        )
    }

    /// Issues one HTTPS GET (with an optional Range header) through WinHTTP. Automatic 3xx
    /// redirect following is disabled on the request handle and every `Location` hop is
    /// validated by `follow_redirect_target` before it is re-requested, so a pinned `https://`
    /// URL can never silently land on a host outside the allowed TikTok download domains.
    fn request_once(
        session: &OwnedHandle,
        url: &str,
        range: Option<(u64, u64)>,
        cancel: Option<&std::sync::atomic::AtomicBool>,
        mut on_chunk: impl FnMut(usize),
        hops_left: usize,
        max_bytes: Option<usize>,
        restrict_redirects: bool,
    ) -> Result<(u32, Vec<u8>), String> {
        let (host, port, path) = parse_https_url(url)?;

        let host_w = wide_null_str(&host);
        // SAFETY: `session.0` is a live WinHTTP session handle and `host_w` is NUL-terminated
        // UTF-16; returned connection handle is checked for null and owned by `OwnedHandle`.
        let conn = unsafe {
            let h = WinHttpConnect(session.0, host_w.as_ptr(), port, 0);
            if h.is_null() {
                return Err(format!("WinHttpConnect failed for {host}:{port}"));
            }
            OwnedHandle(h)
        };

        let verb_w = wide_null_str("GET");
        let path_w = wide_null_str(&path);
        // SAFETY: `conn.0` is a live WinHTTP connection handle (outliving `req` due to drop order),
        // `verb_w` and `path_w` are NUL-terminated UTF-16, and optional version/referrer/accept
        // pointers are null as allowed by `WinHttpOpenRequest`.
        let req = unsafe {
            let h = WinHttpOpenRequest(
                conn.0,
                verb_w.as_ptr(),
                path_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            );
            if h.is_null() {
                return Err(format!("WinHttpOpenRequest failed for {path}"));
            }
            // Disable WinHTTP's automatic redirect following so every 3xx hop goes through the
            // validated `follow_redirect_target` path below instead of silently changing hosts.
            let disable_redirects: Dword = WINHTTP_DISABLE_REDIRECTS;
            let _ = WinHttpSetOption(
                h,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&disable_redirects as *const Dword).cast::<c_void>(),
                std::mem::size_of::<Dword>() as Dword,
            );
            OwnedHandle(h)
        };

        if let Some((start, end_inc)) = range {
            let hdr = wide_null_str(&format!("Range: bytes={start}-{end_inc}\r\n"));
            // SAFETY: `req.0` is a valid open request handle, `hdr` is NUL-terminated UTF-16, and
            // `u32::MAX` tells `WinHttpAddRequestHeaders` to measure length to the NUL terminator.
            unsafe {
                let _ = WinHttpAddRequestHeaders(
                    req.0,
                    hdr.as_ptr(),
                    u32::MAX,
                    WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
                );
            }
        }

        // SAFETY: `req.0` is a valid open request handle; null/zero optional body pointers are
        // valid for GET requests with no request body.
        unsafe {
            if WinHttpSendRequest(req.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0 {
                return Err(format!("WinHttpSendRequest failed for {host}"));
            }
            if WinHttpReceiveResponse(req.0, std::ptr::null_mut()) == 0 {
                return Err(format!("WinHttpReceiveResponse failed for {host}"));
            }
        }

        let mut status: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        // SAFETY: `WINHTTP_QUERY_FLAG_NUMBER` writes a 4-byte `DWORD` into `status`, and
        // `status_len` matches `size_of::<u32>()`.
        unsafe {
            let _ = WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                (&mut status as *mut u32).cast::<c_void>(),
                &mut status_len,
                std::ptr::null_mut(),
            );
        }

        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if hops_left == 0 {
                return Err(format!(
                    "Too many download redirects (limit {MAX_REDIRECT_HOPS})"
                ));
            }
            let next_url = follow_redirect_target(url, req.0, &host, restrict_redirects)?;
            return request_once(
                session,
                &next_url,
                range,
                cancel,
                on_chunk,
                hops_left - 1,
                max_bytes,
                restrict_redirects,
            );
        }

        // Do not buffer a whole installer when a server ignores the Range header.
        let expected = if let Some((start, end)) = range {
            if status != 206 {
                return Err(format!(
                    "CDN did not honor the requested byte range (HTTP {status})"
                ));
            }
            Some(
                end.checked_sub(start)
                    .and_then(|n| n.checked_add(1))
                    .filter(|&n| n <= 128 * 1024 * 1024)
                    .ok_or("Invalid or oversized engine range")? as usize,
            )
        } else {
            None
        };
        let mut body = Vec::with_capacity(expected.unwrap_or(4096));
        let mut scratch = vec![0u8; 64 * 1024];

        loop {
            if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::SeqCst)) {
                return Err("Download cancelled".into());
            }
            let mut avail: u32 = 0;
            // SAFETY: `req.0` has received response headers and `&mut avail` is a valid `u32` out-param.
            if unsafe { WinHttpQueryDataAvailable(req.0, &mut avail) } == 0 {
                return Err("WinHttpQueryDataAvailable failed".into());
            }
            if avail == 0 {
                break;
            }
            let to_read = (avail as usize).min(scratch.len()) as u32;
            let mut read_now: u32 = 0;
            // SAFETY: `to_read <= scratch.len()` guarantees `scratch` has sufficient writable
            // capacity for `WinHttpReadData`, and `&mut read_now` is a valid `u32` out-param.
            if unsafe {
                WinHttpReadData(
                    req.0,
                    scratch.as_mut_ptr().cast::<c_void>(),
                    to_read,
                    &mut read_now,
                )
            } == 0
            {
                return Err("WinHttpReadData failed".into());
            }
            if read_now == 0 {
                break;
            }
            if expected.is_some_and(|n| body.len() + read_now as usize > n) {
                return Err("CDN exceeded requested range".into());
            }
            if max_bytes.is_some_and(|n| body.len() + read_now as usize > n) {
                return Err(format!(
                    "Download exceeds {} MB safety limit",
                    max_bytes.unwrap_or(0) / (1024 * 1024)
                ));
            }
            body.extend_from_slice(&scratch[..read_now as usize]);
            on_chunk(read_now as usize);
        }

        if expected.is_some_and(|n| body.len() != n) {
            return Err("Incomplete byte range received from CDN".into());
        }
        Ok((status, body))
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) mod winhttp_client {
    pub fn https_get_bytes(
        _url: &str,
        _range: Option<(u64, u64)>,
        _cancel: Option<&std::sync::atomic::AtomicBool>,
        _on_chunk: impl FnMut(usize),
    ) -> Result<(u32, Vec<u8>), String> {
        Err("WinHTTP engine updater is only supported on Windows".into())
    }

    pub fn https_get_bytes_user_url(
        _url: &str,
        _max_bytes: usize,
        _cancel: Option<&std::sync::atomic::AtomicBool>,
        _on_chunk: impl FnMut(usize),
    ) -> Result<(u32, Vec<u8>), String> {
        Err("WinHTTP engine updater is only supported on Windows".into())
    }
}
