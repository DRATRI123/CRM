//! Outbound HTTP to addresses that company admins choose (webhooks).
//!
//! An admin-supplied URL must not become a way into the server's own
//! network. Unless private networks are allowed (development), the URL must
//! be https, and every address its host resolves to must be public. The
//! request is then pinned to the checked address, so a second DNS answer
//! cannot swap in an internal one, and redirects are not followed.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use reqwest::Url;

/// Check a URL's shape (no lookup). Returns a message for the person.
pub fn check_url(raw: &str, allow_private: bool) -> Result<Url, String> {
    let raw = raw.trim();
    if raw.len() > 500 {
        return Err("must be at most 500 characters".into());
    }
    let url = Url::parse(raw).map_err(|_| "is not a valid web address".to_owned())?;
    match url.scheme() {
        "https" => {}
        "http" if allow_private => {}
        "http" => return Err("must use https".into()),
        _ => return Err("must be an https address".into()),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("must not contain a user name or password".into());
    }
    if url.fragment().is_some() {
        return Err("must not contain a #fragment".into());
    }
    let Some(host) = url.host_str() else { return Err("needs a host name".into()) };
    if !allow_private {
        if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>()
            && !is_public(ip)
        {
            return Err("points to a private or local address".into());
        }
        let h = host.to_ascii_lowercase();
        if h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") || h.ends_with(".internal") {
            return Err("points to a private or local address".into());
        }
    }
    Ok(url)
}

/// Resolve the host and build a client pinned to a checked address.
pub async fn pinned_client(url: &Url, allow_private: bool, timeout: Duration) -> Result<reqwest::Client, String> {
    let host = url.host_str().ok_or("no host")?.to_owned();
    let port = url.port_or_known_default().ok_or("no port")?;
    let addrs: Vec<SocketAddr> =
        tokio::time::timeout(Duration::from_secs(5), tokio::net::lookup_host((host.as_str(), port)))
            .await
            .map_err(|_| "the host name did not resolve in time".to_owned())?
            .map_err(|_| "the host name does not resolve".to_owned())?
            .collect();
    let Some(first) = addrs.first().copied() else { return Err("the host name does not resolve".into()) };
    if !allow_private && addrs.iter().any(|a| !is_public(a.ip())) {
        return Err("the host resolves to a private or local address".into());
    }
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout)
        .connect_timeout(Duration::from_secs(5))
        .user_agent("Ledger-Webhooks/1");
    if host.parse::<IpAddr>().is_err() {
        builder = builder.resolve(&host, first);
    }
    builder.build().map_err(|e| format!("could not prepare the request: {e}"))
}

/// Globally routable unicast addresses only.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return public_v4(v4);
            }
            let s = v6.segments();
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00 // unique local
                || (s[0] & 0xffc0) == 0xfe80 // link local
                || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
                || (s[0] == 0x0064 && s[1] == 0xff9b) // NAT64
                || v6 == Ipv6Addr::from([0u16, 0, 0, 0, 0, 0, 0, 1]))
        }
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || o[0] == 0
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // carrier-grade NAT
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 198 && (o[1] & 0xfe) == 18) // benchmarking
        || o[0] >= 240)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_addresses_are_refused() {
        for bad in [
            "http://example.com/hook",
            "https://127.0.0.1/x",
            "https://10.1.2.3/",
            "https://169.254.169.254/latest/meta-data",
            "https://[::1]/",
            "https://[fd00::1]/",
            "https://[::ffff:192.168.1.1]/",
            "https://100.64.0.1/",
            "https://localhost:8080/",
            "https://metadata.google.internal/",
            "https://user:pw@example.com/",
            "ftp://example.com/",
            "not a url",
        ] {
            assert!(check_url(bad, false).is_err(), "{bad}");
        }
        for good in ["https://example.com/hooks/crm", "https://8.8.8.8/x", "https://[2606:4700::1111]/"] {
            assert!(check_url(good, false).is_ok(), "{good}");
        }
        assert!(check_url("http://localhost:9000/hook", true).is_ok());
    }
}
