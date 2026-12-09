//! BF-S4-P02: trusted-proxy client IP resolution for the faucet.
//!
//! Pure functions: the rate-limit bucket key depends only on (TCP peer,
//! `X-Forwarded-For` chain, config). No clocks, RNG, I/O or global state.
//! Fail-closed: a forwarded header is honoured only when the direct TCP peer
//! is itself a configured trusted proxy.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use super::config::FaucetConfig;
use super::error::FaucetError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProxyCidr {
    network: IpAddr,
    prefix: u8,
}

fn mask(ip: IpAddr, prefix: u8) -> IpAddr {
    match ip {
        IpAddr::V4(v4) => {
            let prefix = prefix.min(32);
            let bits = u32::from(v4);
            let masked = if prefix == 0 {
                0
            } else {
                bits & (u32::MAX << (32 - prefix))
            };
            IpAddr::V4(Ipv4Addr::from(masked))
        }
        IpAddr::V6(v6) => {
            let prefix = prefix.min(128);
            let bits = u128::from(v6);
            let masked = if prefix == 0 {
                0
            } else {
                bits & (u128::MAX << (128 - prefix))
            };
            IpAddr::V6(Ipv6Addr::from(masked))
        }
    }
}

fn normalize(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => {
            let segments = v6.segments();
            let ipv4_mapped = segments[..5] == [0, 0, 0, 0, 0] && segments[5] == 0xffff;
            if ipv4_mapped {
                v6.to_ipv4().map(IpAddr::V4).unwrap_or(IpAddr::V6(v6))
            } else {
                IpAddr::V6(v6)
            }
        }
        IpAddr::V4(_) => ip,
    }
}

impl ProxyCidr {
    pub(crate) fn parse(text: &str) -> Result<Self, FaucetError> {
        let (address, prefix_text) = text.split_once('/').ok_or_else(|| {
            FaucetError::Config(format!("trusted proxy CIDR needs a prefix: {text}"))
        })?;
        let ip: IpAddr = address
            .parse()
            .map_err(|_| FaucetError::Config(format!("bad trusted proxy CIDR address: {text}")))?;
        let prefix: u8 = prefix_text
            .parse()
            .map_err(|_| FaucetError::Config(format!("bad trusted proxy CIDR prefix: {text}")))?;
        let max = if ip.is_ipv4() { 32 } else { 128 };
        if prefix > max {
            return Err(FaucetError::Config(format!(
                "trusted proxy CIDR prefix {prefix} exceeds {max}: {text}"
            )));
        }
        Ok(Self {
            network: mask(ip, prefix),
            prefix,
        })
    }

    fn contains(&self, ip: IpAddr) -> bool {
        mask(normalize(ip), self.prefix) == self.network
    }

    fn is_catch_all(&self) -> bool {
        self.prefix == 0
    }

    fn is_loopback_only(&self) -> bool {
        match self.network {
            IpAddr::V4(v4) => self.prefix >= 8 && v4.octets()[0] == 127,
            IpAddr::V6(v6) => self.prefix == 128 && v6 == Ipv6Addr::LOCALHOST,
        }
    }
}

fn configured_proxies(config: &FaucetConfig) -> Result<Vec<ProxyCidr>, FaucetError> {
    if config.trusted_proxy_cidrs.is_empty() {
        return Err(FaucetError::Config(
            "trusted_proxy_cidrs must not be empty when trusted_proxy_headers is enabled".into(),
        ));
    }
    config
        .trusted_proxy_cidrs
        .iter()
        .map(|text| ProxyCidr::parse(text))
        .collect()
}

/// Fail-closed config validation for the trusted-proxy mode. The faucet binds
/// loopback only, so only loopback proxy ranges can ever be the TCP peer.
pub fn validate(config: &FaucetConfig) -> Result<(), FaucetError> {
    if !config.trusted_proxy_headers {
        if !config.trusted_proxy_cidrs.is_empty() {
            return Err(FaucetError::Config(
                "trusted_proxy_cidrs requires trusted_proxy_headers = true".into(),
            ));
        }
        return Ok(());
    }
    for cidr in configured_proxies(config)? {
        if cidr.is_catch_all() {
            return Err(FaucetError::Config(
                "trusted proxy CIDR must not be 0.0.0.0/0 or ::/0 (header spoofing)".into(),
            ));
        }
        if !cidr.is_loopback_only() {
            return Err(FaucetError::Config(
                "trusted proxy CIDR must cover loopback only (the faucet binds loopback)".into(),
            ));
        }
    }
    Ok(())
}

/// Resolve the quota bucket key. `forwarded` is the raw `X-Forwarded-For`
/// value; `peer` is the TCP peer supplied by axum's `ConnectInfo`.
pub fn resolve(
    forwarded: Option<&str>,
    peer: Option<SocketAddr>,
    config: &FaucetConfig,
) -> Result<String, FaucetError> {
    let Some(peer) = peer else {
        if config.trusted_proxy_headers {
            return Err(FaucetError::UntrustedProxyHeaders(
                "TCP peer address unavailable; cannot authenticate the proxy".into(),
            ));
        }
        return Ok(IpAddr::V4(Ipv4Addr::LOCALHOST).to_string());
    };
    let peer_ip = normalize(peer.ip());
    if !config.trusted_proxy_headers {
        return Ok(peer_ip.to_string());
    }

    let proxies = configured_proxies(config)?;
    if !proxies.iter().any(|cidr| cidr.contains(peer_ip)) {
        return Err(FaucetError::UntrustedProxyHeaders(format!(
            "TCP peer {peer_ip} is not a trusted proxy"
        )));
    }
    let forwarded = forwarded.ok_or_else(|| {
        FaucetError::UntrustedProxyHeaders("missing X-Forwarded-For from trusted proxy".into())
    })?;
    let hops: Vec<IpAddr> = forwarded
        .split(',')
        .map(|hop| {
            let hop = hop.trim();
            hop.parse::<IpAddr>().map(normalize).map_err(|_| {
                FaucetError::UntrustedProxyHeaders(format!("invalid X-Forwarded-For hop: {hop}"))
            })
        })
        .collect::<Result<_, _>>()?;
    for hop in hops.iter().rev() {
        if !proxies.iter().any(|cidr| cidr.contains(*hop)) {
            return Ok(hop.to_string());
        }
    }
    Err(FaucetError::UntrustedProxyHeaders(
        "every X-Forwarded-For hop is a trusted proxy".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(enabled: bool, cidrs: &[&str]) -> FaucetConfig {
        FaucetConfig {
            trusted_proxy_headers: enabled,
            trusted_proxy_cidrs: cidrs.iter().map(|text| text.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn cidr_parsing_is_strict_and_deterministic() {
        assert!(ProxyCidr::parse("127.0.0.1").is_err());
        assert!(ProxyCidr::parse("127.0.0.1/33").is_err());
        assert!(ProxyCidr::parse("::1/129").is_err());
        let cidr = ProxyCidr::parse("127.0.0.0/8").unwrap();
        assert!(cidr.contains("127.3.4.5".parse().unwrap()));
        assert!(!cidr.contains("128.3.4.5".parse().unwrap()));
        assert!(cidr.is_loopback_only());
        let v6 = ProxyCidr::parse("::1/128").unwrap();
        assert!(v6.contains("::1".parse().unwrap()));
        assert!(v6.is_loopback_only());
    }

    #[test]
    fn config_validation_is_fail_closed() {
        assert!(validate(&config(false, &[])).is_ok());
        assert!(validate(&config(false, &["127.0.0.1/32"])).is_err());
        assert!(validate(&config(true, &[])).is_err());
        assert!(validate(&config(true, &["0.0.0.0/0"])).is_err());
        assert!(validate(&config(true, &["10.0.0.0/8"])).is_err());
        assert!(validate(&config(true, &["127.0.0.1/32"])).is_ok());
    }

    #[test]
    fn proxy_headers_disabled_uses_only_the_tcp_peer() {
        let cfg = config(false, &[]);
        let peer: SocketAddr = "203.0.113.7:4000".parse().unwrap();
        assert_eq!(
            resolve(Some("198.51.100.1"), Some(peer), &cfg).unwrap(),
            "203.0.113.7"
        );
        assert_eq!(resolve(None, None, &cfg).unwrap(), "127.0.0.1");
    }

    #[test]
    fn multi_hop_chain_picks_first_untrusted_from_the_right() {
        let cfg = config(true, &["127.0.0.1/32", "10.0.0.0/8"]);
        let peer: SocketAddr = "127.0.0.1:4000".parse().unwrap();
        assert_eq!(
            resolve(Some("203.0.113.9, 10.1.2.3, 127.0.0.1"), Some(peer), &cfg).unwrap(),
            "203.0.113.9"
        );
    }

    #[test]
    fn spoofed_or_malformed_headers_are_rejected() {
        let cfg = config(true, &["127.0.0.1/32"]);
        let trusted: SocketAddr = "127.0.0.1:4000".parse().unwrap();
        let untrusted: SocketAddr = "203.0.113.7:4000".parse().unwrap();
        assert!(
            resolve(Some("198.51.100.1"), Some(untrusted), &cfg)
                .unwrap_err()
                .code()
                == "bad_proxy_headers"
        );
        assert!(resolve(Some("127.0.0.1, 127.0.0.1"), Some(trusted), &cfg).is_err());
        assert!(resolve(Some("not-an-ip"), Some(trusted), &cfg).is_err());
        assert!(resolve(None, Some(trusted), &cfg).is_err());
        assert!(resolve(Some("198.51.100.1"), None, &cfg).is_err());
    }

    #[test]
    fn ipv4_mapped_ipv6_is_normalized_to_one_bucket() {
        let cfg = config(false, &[]);
        let peer: SocketAddr = "[::ffff:203.0.113.7]:4000".parse().unwrap();
        assert_eq!(resolve(None, Some(peer), &cfg).unwrap(), "203.0.113.7");
    }
}
