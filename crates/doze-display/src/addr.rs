//! Where an instance is reached, as one rule: the daemon makes `InstanceView::address` with [`address_for`] for a
//! running stack, `doze status` does for a stopped one, and every surface prints the field; none splits an endpoint.

/// The port of `host:port`, `[v6]:port` or `unix:/path` (none); the last colon, never the first, so an IPv6 address
/// is not cut inside. `None` when there is no port.
#[must_use]
pub fn port_of(addr: &str) -> Option<&str> {
    let addr = addr
        .strip_prefix("http://")
        .or_else(|| addr.strip_prefix("https://"))
        .unwrap_or(addr);
    if addr.starts_with("unix:") {
        return None;
    }
    let port = match addr.strip_prefix('[') {
        Some(rest) => rest.split_once("]:")?.1,
        // A bare IPv6 address (`::1`) carries no port.
        None => addr.rsplit_once(':').filter(|(h, _)| !h.contains(':'))?.1,
    };
    (port.parse::<u16>().is_ok()).then_some(port)
}

/// Where a client connects: `name:port` where the instance has a name, the name alone when its endpoint is the name;
/// else the endpoint without an `http://`. Empty when there is no endpoint.
#[must_use]
pub fn address_for(domain: &str, endpoint: &str) -> String {
    let bare = endpoint.strip_prefix("http://").unwrap_or(endpoint);
    if bare.is_empty() {
        return String::new();
    }
    if domain.is_empty() || bare.starts_with("unix:") {
        return bare.to_owned();
    }
    match port_of(bare) {
        Some(port) => format!("{domain}:{port}"),
        None => domain.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{address_for as address, port_of};

    /// Every endpoint shape the daemon and doze.hcl make, with and without a name.
    #[test]
    fn an_address_is_made_one_way() {
        let cases = [
            ("db.shop.doze", "127.0.0.4:5432", "db.shop.doze:5432"),
            ("db.shop.doze", "[::1]:5432", "db.shop.doze:5432"),
            ("db.shop.doze", "::1", "db.shop.doze"),
            ("db.shop.doze", "[fe80::1%en0]:6379", "db.shop.doze:6379"),
            ("api.shop.doze", "api.shop.doze", "api.shop.doze"),
            (
                "api.shop.doze",
                "http://127.0.0.4:8080",
                "api.shop.doze:8080",
            ),
            ("q.shop.doze", "unix:/tmp/q.sock", "unix:/tmp/q.sock"),
            ("", "127.0.0.1:8080", "127.0.0.1:8080"),
            ("", "[::1]:8080", "[::1]:8080"),
            ("", "http://127.0.0.1:8080", "127.0.0.1:8080"),
            ("db.shop.doze", "", ""),
            ("", "", ""),
        ];
        for (domain, endpoint, want) in cases {
            assert_eq!(address(domain, endpoint), want, "{domain} {endpoint}");
            // Made from what it made, the same: a surface that re-makes it cannot drift.
            assert_eq!(address(domain, want), want, "{domain} {want}");
        }
    }

    /// A page draws what Open opens, with the client's port dim after a port-less name only.
    #[test]
    fn reach_draws_what_open_opens() {
        let v = |open: &str, address: &str| crate::Instance {
            domain: "api.shop.doze".into(),
            open_url: open.into(),
            address: address.into(),
            url: "http://api.shop.doze".into(),
            ..crate::Instance::default()
        };
        let cases = [
            (
                "http://api.shop.doze",
                "api.shop.doze:8080",
                "http://api.shop.doze",
                Some(":8080"),
            ),
            (
                "http://api.shop.doze:8080",
                "api.shop.doze:8080",
                "http://api.shop.doze:8080",
                None,
            ),
            (
                "https://dev.acme.com",
                "api.shop.doze:8080",
                "https://dev.acme.com",
                None,
            ),
        ];
        for (open, address, want, port) in cases {
            let i = v(open, address);
            let r = crate::reach(&i).unwrap();
            assert_eq!((r.addr.as_ref(), r.port), (want, port), "{open}");
            assert_eq!(crate::address_of(&i), want);
            assert_eq!(crate::address(&i).as_deref(), Some(address));
        }
    }

    #[test]
    fn a_port_is_the_last_part_and_only_a_number() {
        assert_eq!(port_of("[::1]:5432"), Some("5432"));
        assert_eq!(port_of("::1"), None);
        assert_eq!(port_of("127.0.0.1:x"), None);
        assert_eq!(port_of("https://a.doze:8443"), Some("8443"));
        assert_eq!(port_of("unix:/a:1"), None);
    }
}
