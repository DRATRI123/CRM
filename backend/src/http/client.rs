//! Request metadata used for auditing, rate limiting and session records.

use std::net::{IpAddr, SocketAddr};

use axum::{
    extract::{ConnectInfo, FromRequestParts},
    http::{header, request::Parts},
};

use super::{AppState, middleware::RequestId};

#[derive(Debug, Clone, Default)]
pub struct ClientMeta {
    pub ip: Option<IpAddr>,
    pub user_agent: Option<String>,
    pub request_id: Option<String>,
}

impl ClientMeta {
    /// Stable key for rate limiting by client address.
    pub fn ip_key(&self) -> String {
        self.ip.map(|i| i.to_string()).unwrap_or_else(|| "unknown".into())
    }
}

impl FromRequestParts<AppState> for ClientMeta {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let forwarded = parts
            .headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| forwarded_client(v, state.config.trusted_proxy_hops));
        let ip = forwarded.or_else(|| parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip()));
        let user_agent =
            parts.headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).map(|s| s.chars().take(512).collect());
        let request_id = parts.extensions.get::<RequestId>().map(|r| r.0.clone());
        Ok(ClientMeta { ip, user_agent, request_id })
    }
}

/// The client address in an `X-Forwarded-For` value written through `hops` trusted proxies.
///
/// Each proxy appends the address it received the request from, so the last `hops` entries are
/// ours and the client is the `hops`-th from the right. Entries further left are whatever the
/// client sent and are never used.
fn forwarded_client(value: &str, hops: usize) -> Option<IpAddr> {
    if hops == 0 {
        return None;
    }
    let entries: Vec<&str> = value.split(',').map(str::trim).collect();
    let i = entries.len().checked_sub(hops)?;
    entries[i].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::forwarded_client;

    #[test]
    fn client_address_counts_from_the_right() {
        let ip = |s: &str| Some(s.parse().unwrap());
        // One proxy: it appended the real peer; a forged value on the left is ignored.
        assert_eq!(forwarded_client("6.6.6.6, 203.0.113.9", 1), ip("203.0.113.9"));
        assert_eq!(forwarded_client("203.0.113.9", 1), ip("203.0.113.9"));
        // Two proxies (CDN, then Caddy).
        assert_eq!(forwarded_client("6.6.6.6, 203.0.113.9, 10.0.0.2", 2), ip("203.0.113.9"));
        // Fewer entries than proxies, garbage, or proxy trust off: no address from the header.
        assert_eq!(forwarded_client("203.0.113.9", 2), None);
        assert_eq!(forwarded_client("not-an-ip", 1), None);
        assert_eq!(forwarded_client("203.0.113.9", 0), None);
    }
}
