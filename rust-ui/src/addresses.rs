//! What a person types into the address field of the browser: an address, or words to search for. The same
//! rules as `resolveAddressBarInput` in `packages/shared/src/preview.ts`.

use url::{Host, Url};

const SEARCH: &str = "https://www.google.com/search?q=";
/// What follows the scheme of an address that is no web page. Other words before a colon are only words.
const OTHER_SCHEMES: [&str; 14] = [
    "about",
    "blob",
    "chrome",
    "data",
    "file",
    "ftp",
    "javascript",
    "mailto",
    "sms",
    "ssh",
    "tel",
    "view-source",
    "ws",
    "wss",
];

/// Said when somebody types an address of another kind.
pub const ONLY_WEB: &str = "Enter an http or https URL.";

/// The scheme before the colon, in small letters.
fn scheme_of(text: &str) -> Option<String> {
    let (scheme, _) = text.split_once(':')?;
    let mut signs = scheme.chars();
    let starts = signs.next().is_some_and(|sign| sign.is_ascii_alphabetic());
    let goes_on = signs.all(|sign| sign.is_ascii_alphanumeric() || "+.-".contains(sign));
    (starts && goes_on).then(|| scheme.to_ascii_lowercase())
}

/// `scheme://…`, and `http:/…`, which browsers read the same way.
fn has_authority(text: &str) -> bool {
    let Some(scheme) = scheme_of(text) else { return false };
    let rest = &text[scheme.len() + 1..];
    rest.starts_with("//") || (matches!(&*scheme, "http" | "https") && rest.starts_with('/'))
}

fn is_localhost_name(host: &str) -> bool {
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    let is_label = |label: &str| {
        let ends = label.starts_with(|sign: char| sign.is_ascii_alphanumeric())
            && label.ends_with(|sign: char| sign.is_ascii_alphanumeric());
        ends && label.chars().all(|sign| sign.is_ascii_alphanumeric() || sign == '-')
    };
    host.rsplit('.').next() == Some("localhost") && host.split('.').all(is_label)
}

fn is_ipv4_like(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4 && parts.iter().all(|part| (1..=3).contains(&part.len()) && all_digits(part))
}

fn all_digits(text: &str) -> bool {
    text.bytes().all(|sign| sign.is_ascii_digit())
}

/// A name or number that is an address even without a port or a dot.
fn is_address_host(host: &str) -> bool {
    let inside = host.strip_prefix('[').and_then(|host| host.strip_suffix(']'));
    let is_ipv6 =
        |host: &str| !host.is_empty() && host.chars().all(|sign| sign.is_ascii_hexdigit() || ":.".contains(sign));
    is_localhost_name(host) || is_ipv4_like(host) || inside.is_some_and(is_ipv6)
}

/// `name:80`, `name:80/path`
fn is_host_and_port(text: &str) -> bool {
    let Some((host, rest)) = text.split_once(':') else { return false };
    let port = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !host.is_empty() && !host.contains(['/', '?', '#', '@']) && !port.is_empty() && all_digits(port)
}

/// `user@domain` and nothing else, and the last label starts with a letter, so `alice@127.1` is an address.
fn is_email(text: &str) -> bool {
    let Some((user, domain)) = text.split_once('@') else { return false };
    let plain = |text: &str| !text.is_empty() && !text.contains(['@', ':', '/', '?', '#', '\\']);
    let labels: Vec<&str> = domain.strip_suffix('.').unwrap_or(domain).split('.').collect();
    let last = labels.last().is_some_and(|last| last.starts_with(char::is_alphabetic));
    plain(user) && plain(domain) && labels.len() > 1 && last && labels.iter().all(|label| !label.is_empty())
}

/// Whether the address is of this computer.
fn is_here(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(address)) => address.is_loopback() || address.is_unspecified(),
        Some(Host::Ipv6(address)) => {
            let old = address.to_ipv4_mapped().is_some_and(|address| address.is_loopback());
            address.is_loopback() || address.is_unspecified() || old
        }
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            name == "localhost" || name.ends_with(".localhost")
        }
        None => false,
    }
}

/// Whether a link leads to a page that this computer serves itself, such as a dev server.
pub fn is_own(link: &str) -> bool {
    Url::parse(link).is_ok_and(|url| is_here(&url))
}

/// These begin with `http` before they are read, because some of them cannot be read with `https`.
fn starts_here(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    ["localhost", "127.0.0.1", "0.0.0.0", "[::1]", "[::]"]
        .iter()
        .any(|host| text.strip_prefix(host).is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/'])))
}

/// A whole address for what was typed as one: `https`, or `http` on this computer.
pub fn whole(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let scheme = scheme_of(typed);
    if typed.is_empty() || scheme.as_deref().is_some_and(|scheme| OTHER_SCHEMES.contains(&scheme)) {
        return None;
    }
    let is_web = matches!(scheme.as_deref(), Some("http" | "https"));
    let has_scheme = has_authority(typed) || (is_web && !is_host_and_port(typed));
    let http = starts_here(typed);
    let candidate = match (has_scheme, http) {
        (true, _) => typed.to_owned(),
        (false, true) => format!("http://{typed}"),
        (false, false) => format!("https://{typed}"),
    };
    let url = Url::parse(&candidate).ok().filter(|url| matches!(url.scheme(), "http" | "https"))?;
    if !has_scheme && !http && is_here(&url) {
        return Url::parse(&format!("http://{typed}")).ok().map(String::from);
    }
    Some(url.into())
}

fn search(words: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte);
    let coded =
        words.bytes().map(|byte| if plain(byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") });
    std::iter::once(SEARCH.to_owned()).chain(coded).collect()
}

/// The address to open for what was typed, or nothing for an address that is no web page.
pub fn typed(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || has_authority(text) {
        return whole(text);
    }
    let relative =
        text.strip_prefix("//").filter(|rest| !rest.starts_with(['/', '?', '#', '\\', ' ']) && !rest.is_empty());
    let address = relative.unwrap_or(text);
    if address.contains(char::is_whitespace) {
        // Text with spaces is a search, unless it starts with this computer or a number with a port.
        let end = address.find(['/', '?', '#']);
        if let Some(authority) = end.map(|end| &address[..end]) {
            let port =
                authority.rfind(':').filter(|at| !authority[at + 1..].is_empty() && all_digits(&authority[at + 1..]));
            let host = port.map_or(authority, |at| &authority[..at]);
            let fits = if port.is_some() { is_address_host(host) } else { is_localhost_name(host) };
            if let Some(url) = fits.then(|| whole(relative.unwrap_or(text))).flatten() {
                return Some(url);
            }
        }
        return Some(search(text));
    }
    if let Some(scheme) = scheme_of(text) {
        let known = OTHER_SCHEMES.contains(&&*scheme);
        if known || !is_host_and_port(text) {
            return match &*scheme {
                "http" | "https" => whole(text),
                _ if known => None,
                // Such as "std::vector": text and no scheme.
                _ => Some(search(text)),
            };
        }
    }
    if relative.is_none() && is_email(address) {
        let here = Url::parse(&format!("https://{address}")).is_ok_and(|url| is_here(&url));
        if !here {
            return Some(search(text));
        }
    }
    let authority = address.split(['/', '?', '#']).next().unwrap_or_default();
    let place = authority.rsplit_once('@').map_or(authority, |(_, place)| place);
    let port = place.rfind(':').filter(|at| !place[at + 1..].is_empty() && all_digits(&place[at + 1..]));
    let host = port.map_or(place, |at| &place[..at]);
    let dotted = host.strip_suffix('.').unwrap_or(host);
    let has_dots = dotted.contains('.') && dotted.split('.').all(|label| !label.is_empty());
    let is_address = port.is_some() || is_address_host(host) || has_dots;
    Some(is_address.then(|| whole(address)).flatten().unwrap_or_else(|| search(text)))
}

/// The name of the site alone.
pub fn site(url: &str) -> Option<String> {
    Url::parse(url).ok()?.host_str().map(str::to_owned)
}

/// The name of the site, with its port.
pub fn host(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let host = url.host_str()?;
    Some(url.port().map_or(host.to_owned(), |port| format!("{host}:{port}")))
}

/// The address as the start page shows it: without the scheme.
pub fn short(url: &str) -> String {
    let Ok(parsed) = Url::parse(url) else { return url.to_owned() };
    let path = if parsed.path() == "/" { "" } else { parsed.path() };
    let after = |sign: &str, part: Option<&str>| part.map(|part| format!("{sign}{part}")).unwrap_or_default();
    let (query, place) = (after("?", parsed.query()), after("#", parsed.fragment()));
    format!("{}{path}{query}{place}", host(url).unwrap_or_default())
}

/// An address for the list of visited pages, without a name and password in it.
pub fn for_history(url: &str) -> Option<String> {
    let mut url = Url::parse(&whole(url)?).ok()?;
    let _ = (url.set_username(""), url.set_password(None));
    (url.as_str().len() <= 2048).then(|| url.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opens(typed_text: &str, expected: &str) {
        assert_eq!(typed(typed_text).as_deref(), Some(expected), "{typed_text}");
    }

    #[test]
    fn addresses_are_opened() {
        for (text, expected) in [
            ("localhost:3000/?next=https://example.com", "http://localhost:3000/?next=https://example.com"),
            ("//127.0.0.1:44605/health", "http://127.0.0.1:44605/health"),
            ("//example.com/docs", "https://example.com/docs"),
            ("localhost:5173", "http://localhost:5173/"),
            ("127.0.0.1:3000/path", "http://127.0.0.1:3000/path"),
            ("my-box.tailnet.ts.net", "https://my-box.tailnet.ts.net/"),
            ("cnn.com", "https://cnn.com/"),
            ("devbox:8080", "https://devbox:8080/"),
            (" https://example.com/a b ", "https://example.com/a%20b"),
            ("localhost:3000?q=a b", "http://localhost:3000/?q=a%20b"),
            ("127.0.0.1:3000#a b", "http://127.0.0.1:3000/#a%20b"),
            ("example.com:8080", "https://example.com:8080/"),
            ("[::1]:3000", "http://[::1]:3000/"),
            ("app.localhost:5173", "http://app.localhost:5173/"),
            ("app.localhost:5173/hello world", "http://app.localhost:5173/hello%20world"),
            ("api.dev.localhost:3000#my section", "http://api.dev.localhost:3000/#my%20section"),
            ("app.localhost/hello world", "http://app.localhost/hello%20world"),
            ("localhost?q=a b", "http://localhost/?q=a%20b"),
            ("localhost./health", "http://localhost./health"),
            ("localhost.?debug=1", "http://localhost./?debug=1"),
            ("192.168.1.5:3000", "https://192.168.1.5:3000/"),
            ("intranet\\report.pdf", "https://intranet/report.pdf"),
            ("https://alice@example.com", "https://alice@example.com/"),
            ("//alice@example.com", "https://alice@example.com/"),
            ("alice@example.com:8080", "https://alice@example.com:8080/"),
            ("alice@example.com/docs", "https://alice@example.com/docs"),
            ("alice@example.com\\docs", "https://alice@example.com/docs"),
            ("alice@localhost", "http://alice@localhost/"),
            ("alice@app.localhost", "http://alice@app.localhost/"),
            ("alice@127.1", "http://alice@127.0.0.1/"),
            ("alice@192.168.1.5", "https://alice@192.168.1.5/"),
        ] {
            opens(text, expected);
        }
    }

    #[test]
    fn words_are_searched_for() {
        for (text, expected) in [
            ("alice@example.com", "alice%40example.com"),
            ("first.last+tag@mail.example.co.uk", "first.last%2Btag%40mail.example.co.uk"),
            ("alice@127.1.example.com", "alice%40127.1.example.com"),
            ("localhost:3000 is not responding", "localhost%3A3000%20is%20not%20responding"),
            ("-a.localhost:3000/hello world", "-a.localhost%3A3000%2Fhello%20world"),
            ("10.0.0.0/8 vs 172.16.0.0/12", "10.0.0.0%2F8%20vs%20172.16.0.0%2F12"),
            ("16:9/4:3 ratio", "16%3A9%2F4%3A3%20ratio"),
            ("weather", "weather"),
            ("//eslint-disable-next-line", "%2F%2Feslint-disable-next-line"),
            ("what is https://example.com", "what%20is%20https%3A%2F%2Fexample.com"),
            ("what is 10:30", "what%20is%2010%3A30"),
            ("std::vector", "std%3A%3Avector"),
            ("note: buy milk", "note%3A%20buy%20milk"),
            ("ខ្មែរ", "%E1%9E%81%E1%9F%92%E1%9E%98%E1%9F%82%E1%9E%9A"),
        ] {
            opens(text, &format!("{SEARCH}{expected}"));
        }
    }

    #[test]
    fn other_kinds_of_addresses_do_not_open() {
        for text in
            ["mailto:alice@example.com", "about:blank", "javascript:alert(1)", "file:///etc/passwd", "ftp://a.b/", ""]
        {
            assert_eq!(typed(text), None, "{text}");
        }
        assert_eq!(whole("https://user:password@example.com:bad/path"), None);
        assert_eq!(whole("127.0.0.2:3000/path").as_deref(), Some("http://127.0.0.2:3000/path"));
        assert_eq!(whole("127.0.0.2.example.com:3000").as_deref(), Some("https://127.0.0.2.example.com:3000/"));
        assert_eq!(whole("0.0.0.0?debug=1").as_deref(), Some("http://0.0.0.0/?debug=1"));
    }

    #[test]
    fn addresses_are_shown_short() {
        assert_eq!(host("http://localhost:5173/a").as_deref(), Some("localhost:5173"));
        assert_eq!(short("https://example.com/"), "example.com");
        assert_eq!(short("https://example.com/a?b=c#d"), "example.com/a?b=c#d");
        assert_eq!(for_history("https://me:secret@example.com/a").as_deref(), Some("https://example.com/a"));
    }
}
