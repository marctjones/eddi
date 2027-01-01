//! Onion dial helpers.
//!
//! Arti treats a hostname as an onion service only when the name keeps
//! its `.onion` suffix. Stripping the suffix makes Arti look the name up
//! as an ordinary hostname.

/// Return the host name that Arti should dial for an onion service.
///
/// The returned name always ends with `.onion`. A caller that already
/// included the suffix gets the same name back. A caller that omitted
/// the suffix gets it restored. The suffix is never removed.
pub fn onion_dial_host(address: &str) -> String {
    let host = address
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://");
    let host = host.split('/').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    if host.to_ascii_lowercase().ends_with(".onion") {
        host.to_string()
    } else if host.is_empty() {
        String::new()
    } else {
        format!("{host}.onion")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_onion_suffix() {
        assert_eq!(
            onion_dial_host("v2efidtbndrobuqfrs44p2qwmnobc654hernhkurqhxfp22kco7shcqd.onion"),
            "v2efidtbndrobuqfrs44p2qwmnobc654hernhkurqhxfp22kco7shcqd.onion"
        );
    }

    #[test]
    fn keeps_suffix_from_url() {
        assert_eq!(
            onion_dial_host("http://example.onion/status"),
            "example.onion"
        );
        assert_eq!(
            onion_dial_host("https://example.onion:443/"),
            "example.onion"
        );
    }

    #[test]
    fn restores_missing_suffix_without_stripping() {
        assert_eq!(onion_dial_host("example"), "example.onion");
        let kept = onion_dial_host("example.onion");
        assert!(kept.ends_with(".onion"));
        assert_eq!(kept, "example.onion");
    }

    #[test]
    fn does_not_strip_suffix_for_connect() {
        let dialed = onion_dial_host("abcd.onion");
        assert!(
            dialed.ends_with(".onion"),
            "dial host must keep .onion, got {dialed}"
        );
        assert_ne!(dialed, "abcd");
    }
}
