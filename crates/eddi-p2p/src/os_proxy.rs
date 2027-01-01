use url::Url;

/// Resolve the operating system HTTP proxy for outbound HTTPS relay traffic.
///
/// Environment variables are the portable process-level proxy settings. When
/// they are unset, this reads the desktop proxy configuration the operating
/// system already stores.
pub(crate) fn system_proxy_url(destination_host: &str) -> Option<Url> {
    if host_bypasses_proxy(destination_host) {
        return None;
    }
    env_proxy_url().or_else(os_proxy_url)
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

fn os_proxy_url() -> Option<Url> {
    #[cfg(target_os = "macos")]
    {
        macos_proxy_url()
    }
    #[cfg(target_os = "windows")]
    {
        windows_proxy_url()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        linux_proxy_url()
    }
    #[cfg(not(any(unix, windows)))]
    {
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
fn windows_proxy_url() -> Option<Url> {
    let enabled = windows_reg_value("ProxyEnable")?;
    if enabled != "0x1" && enabled != "1" {
        return None;
    }
    let server = windows_reg_value("ProxyServer")?;
    parse_windows_proxy_server(&server)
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
fn parse_windows_proxy_server(server: &str) -> Option<Url> {
    for part in server.split(';') {
        let part = part.trim();
        if let Some(rest) = part.strip_prefix("https=") {
            return parse_proxy_url(rest);
        }
    }
    for part in server.split(';') {
        let part = part.trim();
        if let Some(rest) = part.strip_prefix("http=") {
            return parse_proxy_url(rest);
        }
    }
    if server.contains('=') {
        None
    } else {
        parse_proxy_url(server)
    }
}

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
}
