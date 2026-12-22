//! 회사망 프록시 찾기. 브라우저는 Windows의 인터넷 옵션(자동 구성 스크립트 PAC, 프록시 자동 감지, 고정 프록시)을
//! 따르는데, 앱의 HTTP 클라이언트는 고정 프록시만 따른다. 그래서 접속 전에 Windows(WinHTTP)에게
//! "이 주소는 어느 프록시로 가야 하나"를 물어 그 결과를 쓴다. 파일이나 개인 정보는 다루지 않는다.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyPlan {
    /// `http://host:port`. None이면 직접 연결(또는 알아내지 못함)
    pub proxy: Option<String>,
    /// 사람이 읽을 설명(업데이트 오류에 표시)
    pub note: String,
}

/// WinHTTP가 돌려주는 프록시 목록(`host:port;host2:port`, `http=h:p;https=h2:p`)에서 https용 하나를 고른다.
pub fn pick_proxy(list: &str) -> Option<String> {
    let entries: Vec<&str> = list.split(|c: char| c == ';' || c.is_whitespace()).map(str::trim).filter(|e| !e.is_empty()).collect();
    let mut https = None;
    let mut bare = None;
    let mut http = None;
    for e in entries {
        let low = e.to_ascii_lowercase();
        if low.starts_with("socks") {
            continue;
        }
        if let Some(v) = low.strip_prefix("https=").map(|_| &e[6..]) {
            https.get_or_insert(v.to_string());
        } else if let Some(v) = low.strip_prefix("http=").map(|_| &e[5..]) {
            http.get_or_insert(v.to_string());
        } else if !e.contains('=') {
            bare.get_or_insert(e.to_string());
        }
    }
    let pick = https.or(bare).or(http)?;
    let pick = pick.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string();
    if pick.is_empty() || !pick.contains(':') && pick.contains(' ') {
        return None;
    }
    Some(format!("http://{pick}"))
}

#[cfg(not(windows))]
pub fn proxy_for_url(_url: &str) -> ProxyPlan {
    ProxyPlan { proxy: None, note: "Windows에서만 확인합니다".into() }
}

#[cfg(windows)]
pub fn proxy_for_url(url: &str) -> ProxyPlan {
    use windows::core::{w, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{GlobalFree, HGLOBAL};
    use windows::Win32::Networking::WinHttp::*;
    unsafe {
        // WinHTTP가 GlobalAlloc으로 만든 문자열을 복사하고 해제한다
        let take = |p: PWSTR| -> Option<String> {
            if p.is_null() {
                return None;
            }
            let s = p.to_string().ok();
            let _ = GlobalFree(Some(HGLOBAL(p.0 as *mut core::ffi::c_void)));
            s
        };
        let mut ie: WINHTTP_CURRENT_USER_IE_PROXY_CONFIG = core::mem::zeroed();
        if WinHttpGetIEProxyConfigForCurrentUser(&mut ie).is_err() {
            return ProxyPlan { proxy: None, note: "Windows의 프록시 설정을 읽지 못했습니다".into() };
        }
        let auto = ie.fAutoDetect.as_bool();
        let pac = take(ie.lpszAutoConfigUrl);
        let fixed = take(ie.lpszProxy);
        let _bypass = take(ie.lpszProxyBypass);
        let mut note = String::new();
        if auto || pac.is_some() {
            let session = WinHttpOpen(w!("ModuZIP"), WINHTTP_ACCESS_TYPE_NO_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
            if session.is_null() {
                note.push_str("WinHTTP를 열지 못했습니다. ");
            } else {
                let pac_w: Vec<u16> = pac.as_deref().unwrap_or("").encode_utf16().chain(Some(0)).collect();
                let mut opts: WINHTTP_AUTOPROXY_OPTIONS = core::mem::zeroed();
                opts.dwFlags = (if auto { WINHTTP_AUTOPROXY_AUTO_DETECT } else { 0 }) | (if pac.is_some() { WINHTTP_AUTOPROXY_CONFIG_URL } else { 0 });
                opts.dwAutoDetectFlags = if auto { WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A } else { 0 };
                if pac.is_some() {
                    opts.lpszAutoConfigUrl = PCWSTR(pac_w.as_ptr());
                }
                opts.fAutoLogonIfChallenged = true.into();
                let url_w: Vec<u16> = url.encode_utf16().chain(Some(0)).collect();
                let mut info: WINHTTP_PROXY_INFO = core::mem::zeroed();
                let r = WinHttpGetProxyForUrl(session, PCWSTR(url_w.as_ptr()), &mut opts, &mut info);
                let _ = WinHttpCloseHandle(session);
                match r {
                    Ok(()) => {
                        let direct = info.dwAccessType == WINHTTP_ACCESS_TYPE_NO_PROXY;
                        let list = take(info.lpszProxy);
                        let _ = take(info.lpszProxyBypass);
                        if direct {
                            return ProxyPlan { proxy: None, note: format!("{}이(가) 직접 연결(DIRECT)로 안내했습니다", if pac.is_some() { "자동 구성 스크립트(PAC)" } else { "프록시 자동 감지" }) };
                        }
                        if let Some(px) = list.as_deref().and_then(pick_proxy) {
                            return ProxyPlan { note: format!("{} 결과: {}", if pac.is_some() { "자동 구성 스크립트(PAC)" } else { "프록시 자동 감지" }, px), proxy: Some(px) };
                        }
                        note.push_str("PAC/자동 감지가 쓸 수 있는 프록시를 주지 않았습니다. ");
                    }
                    Err(e) => note.push_str(&format!("PAC/자동 감지를 해석하지 못했습니다({e}). ")),
                }
            }
        }
        if let Some(px) = fixed.as_deref().and_then(pick_proxy) {
            return ProxyPlan { note: format!("{note}고정 프록시 {px}"), proxy: Some(px) };
        }
        ProxyPlan { proxy: None, note: if note.is_empty() { "프록시 설정 없음".into() } else { note.trim().to_string() } }
    }
}

#[cfg(test)]
mod tests {
    use super::pick_proxy;

    #[test]
    fn picks_https_then_bare_then_http() {
        assert_eq!(pick_proxy("proxy.corp:8080"), Some("http://proxy.corp:8080".into()));
        assert_eq!(pick_proxy("http=a:80;https=b:443"), Some("http://b:443".into()));
        assert_eq!(pick_proxy("http=a:80"), Some("http://a:80".into()));
        assert_eq!(pick_proxy("p1:8080;p2:8080"), Some("http://p1:8080".into()));
        assert_eq!(pick_proxy("socks=s:1080;p:3128"), Some("http://p:3128".into()));
        assert_eq!(pick_proxy("http://x:3128/"), Some("http://x:3128".into()));
        assert_eq!(pick_proxy("socks=s:1080"), None);
        assert_eq!(pick_proxy(""), None);
    }
}
