//! What a web page may open. Apart from the pages themselves, so that it is tested on every system.

use url::{Host, Url};

/// A server that no page may reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closed {
    /// None for this computer, which has many names.
    host: Option<String>,
    port: u16,
}

impl Closed {
    /// The server at this address, or nothing if it is no web address.
    pub fn at(address: &str) -> Option<Self> {
        let url = Url::parse(address).ok()?;
        let port = url.port_or_known_default()?;
        let host = url.host_str()?.to_owned();
        Some(Closed { host: (!is_here(&url)).then_some(host), port })
    }

    pub fn here(port: u16) -> Self {
        Closed { host: None, port }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// A pattern that finds all addresses of this server, and some others.
    pub fn pattern(&self) -> String {
        format!("*://*:{}/*", self.port)
    }

    fn covers(&self, url: &Url) -> bool {
        // Any name can lead to this computer, so there the port alone decides.
        url.port_or_known_default() == Some(self.port)
            && self.host.as_deref().is_none_or(|host| url.host_str() == Some(host))
    }
}

fn is_here(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(address)) => address.is_loopback() || address.is_unspecified(),
        Some(Host::Ipv6(address)) => address.is_loopback() || address.is_unspecified(),
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            name == "localhost" || name.ends_with(".localhost")
        }
        None => false,
    }
}

pub fn is_closed(address: &str, closed: &[Closed]) -> bool {
    Url::parse(address).is_ok_and(|url| {
        // The address inside `blob:` is that of the page that made it.
        let inner = (url.scheme() == "blob").then(|| Url::parse(url.path()).ok()).flatten();
        let url = inner.as_ref().unwrap_or(&url);
        closed.iter().any(|closed| closed.covers(url))
    })
}

/// Pages from the web and nothing else: no local files, no settings pages, no other programs.
pub fn may_open(address: &str, closed: &[Closed]) -> bool {
    let is_web = Url::parse(address).is_ok_and(|url| match url.scheme() {
        "http" | "https" => url.has_host(),
        "blob" | "data" => true,
        "about" => matches!(url.path(), "blank" | "srcdoc"),
        _ => false,
    });
    is_web && !is_closed(address, closed)
}

/// Whether the address belongs to another program, such as one for mail. What Windows does by itself with
/// `ms-settings:`, `search-ms:` and others like them is not for a page, and neither is anything with files.
pub fn is_for_program(address: &str) -> bool {
    let own = ["http", "https", "ws", "wss", "ftp", "blob", "data", "about", "file", "filesystem", "javascript"];
    let browser = ["edge", "chrome", "chrome-extension", "extension", "devtools", "view-source", "res", "shell"];
    Url::parse(address).is_ok_and(|url| {
        let scheme = url.scheme();
        let windows = scheme.starts_with("ms-") || scheme.starts_with("microsoft") || scheme.starts_with("search");
        !windows && !own.contains(&scheme) && !browser.contains(&scheme)
    })
}

/// Names of profiles are names of folders, with few signs allowed. Two different ones never become one.
pub fn profile_name(profile: &str) -> String {
    let mut name = String::from("p-");
    for byte in profile.bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() {
            name.push(char::from(byte));
        } else {
            name.push_str(&format!("_{byte:02x}"));
        }
    }
    // Windows and WebView2 allow 64 signs.
    if name.len() <= 60 {
        return name;
    }
    let hash = profile
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3));
    format!("{}-{hash:016x}", &name[..40])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_web_opens() {
        for address in [
            "https://example.com/a?b#c",
            "http://localhost:5173/",
            "about:blank",
            "blob:https://example.com/1",
            "data:text/html,hello",
        ] {
            assert!(may_open(address, &[]), "{address}");
        }
        for address in [
            "file:///C:/Users/me/secret.txt",
            "FILE:///etc/passwd",
            "edge://settings",
            "chrome://version",
            "about:version",
            "javascript:alert(1)",
            "ms-settings:network",
            "view-source:https://example.com",
            "mailto:a@example.com",
            "",
        ] {
            assert!(!may_open(address, &[]), "{address}");
        }
    }

    #[test]
    fn only_harmless_links_go_to_other_programs() {
        for address in ["mailto:a@example.com", "tel:123", "vscode://file/x", "slack://open"] {
            assert!(is_for_program(address) && !may_open(address, &[]), "{address}");
        }
        for address in [
            "https://example.com/",
            "file:///C:/x.exe",
            "javascript:alert(1)",
            "ms-settings:network",
            "ms-msdt:/id",
            "search-ms:query=x",
            "microsoft-edge:https://example.com",
            "edge://settings",
            "shell:startup",
            "",
        ] {
            assert!(!is_for_program(address), "{address}");
        }
    }

    #[test]
    fn no_page_gets_to_the_servers_of_the_app() {
        let closed = [Closed::at("http://127.0.0.1:14073").unwrap(), Closed::at("https://box.example/").unwrap()];
        for address in [
            "http://127.0.0.1:14073/api/x",
            "http://localhost:14073/",
            "http://a.localhost.:14073/",
            "http://[::1]:14073/",
            "http://2130706433:14073/",
            "http://name-that-leads-here.example:14073/",
            "ws://localhost:14073/ws",
            "blob:http://localhost:14073/1",
            "https://box.example/threads",
        ] {
            assert!(is_closed(address, &closed), "{address}");
            assert!(!may_open(address, &closed), "{address}");
        }
        for address in ["http://localhost:5173/", "https://example.com/?a=http://localhost:14073/", "about:blank"] {
            assert!(may_open(address, &closed), "{address}");
        }
    }

    #[test]
    fn profiles_stay_apart() {
        let names = ["default", "work.a", "work_a", "Work.a", "work-a", "ការងារ"].map(profile_name);
        for (place, name) in names.iter().enumerate() {
            assert!(!names[..place].contains(name));
            assert!(name.len() <= 64 && name.bytes().all(|sign| sign.is_ascii_alphanumeric() || b"-_".contains(&sign)));
        }
        let long = |end: &str| profile_name(&format!("{}{end}", "x".repeat(63)));
        assert_ne!(long("1"), long("2"));
        assert!(long("1").len() <= 64);
    }
}
