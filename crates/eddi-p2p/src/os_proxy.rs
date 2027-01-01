use iroh::RelayUrl;
use url::Url;

/// Resolve the operating system HTTP proxy for outbound HTTPS relay traffic.
///
/// Environment variables are the portable process-level proxy settings. When
/// they are unset, this reads the desktop proxy configuration the operating
/// system already stores, including Windows PAC and auto-detect.
pub(crate) fn system_proxy_url(relay: &RelayUrl) -> Option<Url> {
    let destination_host = relay.host_str().unwrap_or("");
    if host_bypasses_proxy(destination_host) {
        return None;
    }
    env_proxy_url().or_else(|| os_proxy_url(relay))
}

fn env_proxy_url() -> Option<Url> {
    const KEYS: [&str; 6] = [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ];
    for key in KEYS {
        if let Ok(value) = std::env::var(key) {
            if let Some(url) = parse_proxy_url(&value) {
                return Some(url);
            }
        }
    }
    None
}

fn host_bypasses_proxy(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    let Some(raw) = std::env::var("NO_PROXY")
        .ok()
        .or_else(|| std::env::var("no_proxy").ok())
    else {
        return false;
    };
    raw.split(',').any(|entry| {
        let entry = entry.trim().trim_end_matches('.').to_ascii_lowercase();
        if entry.is_empty() {
            return false;
        }
        if entry == "*" {
            return true;
        }
        host == entry || host.ends_with(&format!(".{entry}"))
    })
}

fn parse_proxy_url(value: &str) -> Option<Url> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(url) = value.parse::<Url>() {
        if url.host_str().is_some() {
            return Some(url);
        }
    }
    format!("http://{value}").parse().ok()
}

fn os_proxy_url(relay: &RelayUrl) -> Option<Url> {
    #[cfg(target_os = "macos")]
    {
        let _ = relay;
        macos_proxy_url()
    }
    #[cfg(target_os = "windows")]
    {
        windows_proxy_url(relay)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = relay;
        linux_proxy_url()
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = relay;
        None
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_proxy_url() -> Option<Url> {
    let mode = gsettings_get("org.gnome.system.proxy", "mode")?;
    if mode != "manual" {
        return None;
    }
    proxy_from_host_port(
        gsettings_get("org.gnome.system.proxy.https", "host"),
        gsettings_get("org.gnome.system.proxy.https", "port"),
    )
    .or_else(|| {
        proxy_from_host_port(
            gsettings_get("org.gnome.system.proxy.http", "host"),
            gsettings_get("org.gnome.system.proxy.http", "port"),
        )
    })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn gsettings_get(schema: &str, key: &str) -> Option<String> {
    let output = std::process::Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout);
    let value = value.trim().trim_matches('\'').trim_matches('"').trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

#[cfg(target_os = "macos")]
fn macos_proxy_url() -> Option<Url> {
    let output = std::process::Command::new("scutil")
        .arg("--proxy")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let https_enabled = scutil_value(&text, "HTTPSEnable").as_deref() == Some("1");
    let http_enabled = scutil_value(&text, "HTTPEnable").as_deref() == Some("1");
    if https_enabled {
        if let Some(url) = proxy_from_host_port(
            scutil_value(&text, "HTTPSProxy"),
            scutil_value(&text, "HTTPSPort"),
        ) {
            return Some(url);
        }
    }
    if http_enabled {
        return proxy_from_host_port(
            scutil_value(&text, "HTTPProxy"),
            scutil_value(&text, "HTTPPort"),
        );
    }
    None
}

#[cfg(target_os = "macos")]
fn scutil_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim();
        let (found, value) = line.split_once(':')?;
        if found.trim() == key {
            let value = value.trim();
            if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            }
        } else {
            None
        }
    })
}

#[cfg(target_os = "windows")]
fn windows_proxy_url(relay: &RelayUrl) -> Option<Url> {
    let config = windows_ie_proxy_config();
    if let Some(config) = config.as_ref() {
        if windows_destination_bypassed(relay.host_str().unwrap_or(""), config.bypass.as_deref()) {
            return None;
        }
        if config.auto_detect || config.auto_config_url.is_some() {
            if let Some(proxy) = windows_autoproxy_for_url(relay, config) {
                return Some(proxy);
            }
        }
        if let Some(server) = config.proxy.as_deref() {
            return parse_windows_proxy_server(server);
        }
    }
    windows_static_proxy_from_registry()
}

#[cfg(target_os = "windows")]
fn windows_static_proxy_from_registry() -> Option<Url> {
    let enabled = windows_reg_value("ProxyEnable")?;
    if enabled != "0x1" && enabled != "1" {
        return None;
    }
    let server = windows_reg_value("ProxyServer")?;
    parse_windows_proxy_server(&server)
}

#[cfg(target_os = "windows")]
struct WindowsIeProxyConfig {
    auto_detect: bool,
    auto_config_url: Option<String>,
    proxy: Option<String>,
    bypass: Option<String>,
}

#[cfg(target_os = "windows")]
fn windows_ie_proxy_config() -> Option<WindowsIeProxyConfig> {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpGetIEProxyConfigForCurrentUser, WINHTTP_CURRENT_USER_IE_PROXY_CONFIG,
    };

    let mut raw = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG {
        fAutoDetect: 0,
        lpszAutoConfigUrl: std::ptr::null_mut(),
        lpszProxy: std::ptr::null_mut(),
        lpszProxyBypass: std::ptr::null_mut(),
    };
    let ok = unsafe { WinHttpGetIEProxyConfigForCurrentUser(&mut raw) };
    if ok == 0 {
        return None;
    }
    let config = WindowsIeProxyConfig {
        auto_detect: raw.fAutoDetect != 0,
        auto_config_url: utf16_ptr_to_string(raw.lpszAutoConfigUrl),
        proxy: utf16_ptr_to_string(raw.lpszProxy),
        bypass: utf16_ptr_to_string(raw.lpszProxyBypass),
    };
    unsafe {
        if !raw.lpszAutoConfigUrl.is_null() {
            GlobalFree(raw.lpszAutoConfigUrl as _);
        }
        if !raw.lpszProxy.is_null() {
            GlobalFree(raw.lpszProxy as _);
        }
        if !raw.lpszProxyBypass.is_null() {
            GlobalFree(raw.lpszProxyBypass as _);
        }
    }
    Some(config)
}

#[cfg(target_os = "windows")]
fn windows_autoproxy_for_url(relay: &RelayUrl, config: &WindowsIeProxyConfig) -> Option<Url> {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpGetProxyForUrl, WinHttpOpen, WINHTTP_ACCESS_TYPE_NO_PROXY,
        WINHTTP_AUTOPROXY_AUTO_DETECT, WINHTTP_AUTOPROXY_CONFIG_URL, WINHTTP_AUTOPROXY_OPTIONS,
        WINHTTP_AUTO_DETECT_TYPE_DHCP, WINHTTP_AUTO_DETECT_TYPE_DNS_A, WINHTTP_PROXY_INFO,
    };

    let session = unsafe {
        WinHttpOpen(
            windows_wide("eddi-p2p").as_ptr(),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    if session.is_null() {
        return None;
    }

    let destination = windows_wide(&relay_https_url(relay));
    let pac_url = config
        .auto_config_url
        .as_deref()
        .map(windows_wide)
        .unwrap_or_default();
    let mut flags = 0;
    if config.auto_detect {
        flags |= WINHTTP_AUTOPROXY_AUTO_DETECT;
    }
    if config.auto_config_url.is_some() {
        flags |= WINHTTP_AUTOPROXY_CONFIG_URL;
    }
    let mut options = WINHTTP_AUTOPROXY_OPTIONS {
        dwFlags: flags,
        dwAutoDetectFlags: WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A,
        lpszAutoConfigUrl: if pac_url.is_empty() {
            std::ptr::null()
        } else {
            pac_url.as_ptr()
        },
        lpvReserved: std::ptr::null_mut(),
        dwReserved: 0,
        fAutoLogonIfChallenged: 1,
    };
    let mut info = WINHTTP_PROXY_INFO {
        dwAccessType: 0,
        lpszProxy: std::ptr::null_mut(),
        lpszProxyBypass: std::ptr::null_mut(),
    };
    let ok =
        unsafe { WinHttpGetProxyForUrl(session, destination.as_ptr(), &mut options, &mut info) };
    let proxy = if ok != 0 {
        utf16_ptr_to_string(info.lpszProxy).and_then(|list| parse_windows_proxy_server(&list))
    } else {
        None
    };
    unsafe {
        if !info.lpszProxy.is_null() {
            GlobalFree(info.lpszProxy as _);
        }
        if !info.lpszProxyBypass.is_null() {
            GlobalFree(info.lpszProxyBypass as _);
        }
        WinHttpCloseHandle(session);
    }
    proxy
}

#[cfg(target_os = "windows")]
fn windows_destination_bypassed(host: &str, bypass: Option<&str>) -> bool {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let Some(bypass) = bypass else {
        return false;
    };
    bypass.split([';', ' ', ',']).any(|entry| {
        let entry = entry.trim().trim_end_matches('.').to_ascii_lowercase();
        if entry.is_empty() {
            return false;
        }
        if entry == "<local>" {
            return !host.contains('.');
        }
        host == entry || host.ends_with(&format!(".{entry}")) || wildcard_match(&host, &entry)
    })
}

#[cfg(target_os = "windows")]
fn wildcard_match(host: &str, pattern: &str) -> bool {
    let Some(suffix) = pattern.strip_prefix("*.") else {
        return false;
    };
    host == suffix || host.ends_with(&format!(".{suffix}"))
}

#[cfg(target_os = "windows")]
fn windows_reg_value(name: &str) -> Option<String> {
    let output = std::process::Command::new("reg")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings",
            "/v",
            name,
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines().find_map(|line| {
        let line = line.trim();
        if !line.starts_with(name) {
            return None;
        }
        line.split_whitespace().last().map(str::to_string)
    })
}

#[cfg(target_os = "windows")]
fn utf16_ptr_to_string(ptr: *mut u16) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut len = 0;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf16(std::slice::from_raw_parts(ptr, len)).ok()
    }
}

#[cfg(target_os = "windows")]
fn windows_wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
fn relay_https_url(relay: &RelayUrl) -> String {
    let mut url = relay.to_string();
    if !url.ends_with('/') {
        url.push('/');
    }
    url
}

#[cfg(any(test, target_os = "windows"))]
fn parse_windows_proxy_server(server: &str) -> Option<Url> {
    let mut https = None;
    let mut http = None;
    let mut socks = None;
    let mut plain = None;
    for part in server.split([';', ' ']) {
        let part = part.trim();
        if part.is_empty() || part.eq_ignore_ascii_case("DIRECT") {
            continue;
        }
        if let Some(rest) = strip_proxy_scheme(part, "https") {
            https = parse_proxy_url(rest);
            continue;
        }
        if let Some(rest) = strip_proxy_scheme(part, "http") {
            http = parse_proxy_url(rest);
            continue;
        }
        if let Some(rest) =
            strip_proxy_scheme(part, "socks").or_else(|| strip_proxy_scheme(part, "socks5"))
        {
            socks = parse_socks_proxy(rest);
            continue;
        }
        if let Some(rest) = part
            .strip_prefix("PROXY ")
            .or_else(|| part.strip_prefix("proxy "))
        {
            plain = parse_proxy_url(rest);
            continue;
        }
        if !part.contains('=') {
            plain = parse_proxy_url(part);
        }
    }
    https.or(http).or(plain).or(socks)
}

#[cfg(any(test, target_os = "windows"))]
fn strip_proxy_scheme<'a>(part: &'a str, scheme: &str) -> Option<&'a str> {
    let lower = part.to_ascii_lowercase();
    let prefix = format!("{scheme}=");
    let uri_prefix = format!("{scheme}://");
    if lower.starts_with(&prefix) {
        Some(part[prefix.len()..].trim())
    } else if lower.starts_with(&uri_prefix) {
        Some(part)
    } else {
        None
    }
}

#[cfg(any(test, target_os = "windows"))]
fn parse_socks_proxy(value: &str) -> Option<Url> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if value.contains("://") {
        return parse_proxy_url(value);
    }
    parse_proxy_url(&format!("socks5://{value}"))
}

#[cfg(unix)]
fn proxy_from_host_port(host: Option<String>, port: Option<String>) -> Option<Url> {
    let host = host?;
    if host.is_empty() {
        return None;
    }
    let port = port.unwrap_or_else(|| "8080".into());
    parse_proxy_url(&format!("{host}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proxy_urls_with_or_without_scheme() {
        assert_eq!(
            parse_proxy_url("http://proxy.example:8080")
                .unwrap()
                .as_str(),
            "http://proxy.example:8080/"
        );
        assert_eq!(
            parse_proxy_url("proxy.example:3128").unwrap().host_str(),
            Some("proxy.example")
        );
    }

    #[test]
    fn parses_windows_pac_and_static_proxy_lists() {
        assert_eq!(
            parse_windows_proxy_server("PROXY proxy.example:8080; DIRECT")
                .unwrap()
                .host_str(),
            Some("proxy.example")
        );
        assert_eq!(
            parse_windows_proxy_server("https=secure.example:443;http=proxy.example:8080")
                .unwrap()
                .host_str(),
            Some("secure.example")
        );
        assert!(parse_windows_proxy_server("DIRECT").is_none());
    }
}
