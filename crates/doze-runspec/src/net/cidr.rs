use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::Error;

/// An address with a prefix length: a subnet (`10.77.0.0/24`) or an address inside one (`10.77.0.5/24`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Cidr {
    address: IpAddr,
    prefix: u8,
}

fn bits(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(v4) => u128::from(u32::from(v4)),
        IpAddr::V6(v6) => u128::from(v6),
    }
}

impl Cidr {
    /// An address and a prefix length, or `None` if the prefix is longer than the address.
    #[must_use]
    pub fn new(address: IpAddr, prefix: u8) -> Option<Self> {
        let cidr = Self { address, prefix };
        (prefix <= cidr.width()).then_some(cidr)
    }

    /// The address as written, which may have host bits set.
    #[must_use]
    pub fn address(&self) -> IpAddr {
        self.address
    }

    /// The prefix length.
    #[must_use]
    pub fn prefix(&self) -> u8 {
        self.prefix
    }

    /// Whether this is an IPv4 subnet.
    #[must_use]
    pub fn is_ipv4(&self) -> bool {
        self.address.is_ipv4()
    }

    fn width(&self) -> u8 {
        if self.is_ipv4() { 32 } else { 128 }
    }

    fn host_mask(&self) -> u128 {
        let host_bits = u32::from(self.width() - self.prefix);
        1u128.checked_shl(host_bits).map_or(u128::MAX, |n| n - 1)
    }

    fn address_at(&self, value: u128) -> IpAddr {
        if self.is_ipv4() {
            IpAddr::V4(Ipv4Addr::from(u32::try_from(value).unwrap_or(u32::MAX)))
        } else {
            IpAddr::V6(Ipv6Addr::from(value))
        }
    }

    /// The subnet with its host bits cleared: `10.77.0.9/24` gives `10.77.0.0/24`.
    #[must_use]
    pub fn network(&self) -> Self {
        Self {
            address: self.address_at(bits(self.address) & !self.host_mask()),
            prefix: self.prefix,
        }
    }

    /// The first address of the subnet (the network address).
    #[must_use]
    pub fn first(&self) -> IpAddr {
        self.network().address
    }

    /// The last address of the subnet (the broadcast address, for IPv4).
    #[must_use]
    pub fn last(&self) -> IpAddr {
        self.address_at(bits(self.address) | self.host_mask())
    }

    /// How many addresses the subnet holds, the first and last included; `u128::MAX` for `::/0`.
    #[must_use]
    pub fn size(&self) -> u128 {
        self.host_mask().saturating_add(1)
    }

    /// The address `offset` places after the first one, if the subnet is that large.
    #[must_use]
    pub fn nth(&self, offset: u128) -> Option<IpAddr> {
        (offset <= self.host_mask()).then(|| self.address_at(bits(self.first()) + offset))
    }

    /// How far `address` is from the first one, if it is in the subnet.
    #[must_use]
    pub fn offset_of(&self, address: IpAddr) -> Option<u128> {
        self.contains(address)
            .then(|| bits(address) - bits(self.first()))
    }

    /// Whether `address` is of the same family and inside the subnet.
    #[must_use]
    pub fn contains(&self, address: IpAddr) -> bool {
        address.is_ipv4() == self.is_ipv4()
            && bits(address) & !self.host_mask() == bits(self.first())
    }

    /// Whether the two subnets share any address.
    #[must_use]
    pub fn overlaps(&self, other: &Self) -> bool {
        self.contains(other.first()) || other.contains(self.first())
    }

    /// Whether every address of `other` is in this subnet.
    #[must_use]
    pub fn covers(&self, other: &Self) -> bool {
        self.prefix <= other.prefix && self.contains(other.first())
    }

    /// The `index`-th subnet of `prefix` length inside this one, for cutting a pool into equal slices.
    #[must_use]
    pub fn slice(&self, prefix: u8, index: u128) -> Option<Self> {
        if prefix < self.prefix || prefix > self.width() {
            return None;
        }
        let step = 1u128.checked_shl(u32::from(self.width() - prefix))?;
        let count = 1u128
            .checked_shl(u32::from(prefix - self.prefix))
            .unwrap_or(u128::MAX);
        let start = bits(self.first()).checked_add(step.checked_mul(index)?)?;
        (index < count).then(|| Self {
            address: self.address_at(start),
            prefix,
        })
    }
}

impl FromStr for Cidr {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        let bad = || {
            Error::invalid(format!(
                "invalid CIDR address: {}",
                crate::signal::clip(text)
            ))
        };
        let (address, prefix) = text.split_once('/').ok_or_else(bad)?;
        let plain = !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_digit());
        let prefix: u8 = prefix.parse().ok().filter(|_| plain).ok_or_else(bad)?;
        let address: IpAddr = address.parse().map_err(|_| bad())?;
        Self::new(address, prefix).ok_or_else(bad)
    }
}

impl TryFrom<String> for Cidr {
    type Error = Error;

    fn try_from(text: String) -> Result<Self, Error> {
        text.parse()
    }
}

impl From<Cidr> for String {
    fn from(cidr: Cidr) -> Self {
        cidr.to_string()
    }
}

impl fmt::Display for Cidr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.address, self.prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(text: &str) -> Cidr {
        text.parse().unwrap()
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn parses_and_prints() {
        assert_eq!(c("10.77.0.9/24").to_string(), "10.77.0.9/24");
        assert_eq!(c("10.77.0.9/24").network().to_string(), "10.77.0.0/24");
        assert_eq!(c("fd00:77::1/64").network().to_string(), "fd00:77::/64");
        for bad in [
            "",
            "banana",
            "10.0.0.0",
            "10.0.0.0/33",
            "10.0.0.0/-1",
            "10.0.0.0/+8",
            "::/129",
            "10.0.0/8",
            "/8",
        ] {
            assert_eq!(
                bad.parse::<Cidr>().unwrap_err().to_string(),
                format!("invalid CIDR address: {bad}")
            );
        }
        let json = serde_json::to_string(&c("10.0.0.0/8")).unwrap();
        assert_eq!(json, "\"10.0.0.0/8\"");
        assert_eq!(
            serde_json::from_str::<Cidr>(&json).unwrap(),
            c("10.0.0.0/8")
        );
    }

    #[test]
    fn first_last_size_and_nth() {
        let net = c("10.77.0.0/24");
        assert_eq!(
            (net.first(), net.last(), net.size()),
            (ip("10.77.0.0"), ip("10.77.0.255"), 256)
        );
        assert_eq!(net.nth(1), Some(ip("10.77.0.1")));
        assert_eq!(net.nth(256), None);
        assert_eq!(net.offset_of(ip("10.77.0.50")), Some(50));
        assert_eq!(net.offset_of(ip("10.78.0.50")), None);
        assert_eq!(c("10.0.0.5/32").size(), 1);
        assert_eq!(c("0.0.0.0/0").last(), ip("255.255.255.255"));
        assert_eq!(c("::/0").size(), u128::MAX);
        assert_eq!(c("fd00::/64").nth(2), Some(ip("fd00::2")));
    }

    #[test]
    fn contains_overlaps_and_covers() {
        let net = c("10.77.0.0/24");
        assert!(
            net.contains(ip("10.77.0.255"))
                && !net.contains(ip("10.77.1.0"))
                && !net.contains(ip("::1"))
        );
        assert!(net.overlaps(&c("10.77.0.128/25")) && c("10.77.0.128/25").overlaps(&net));
        assert!(net.overlaps(&c("10.0.0.0/8")) && !net.overlaps(&c("10.78.0.0/24")));
        assert!(!net.overlaps(&c("fd00::/8")));
        assert!(c("10.0.0.0/8").covers(&net) && !net.covers(&c("10.0.0.0/8")) && net.covers(&net));
    }

    #[test]
    fn slices_cut_a_pool_evenly() {
        let pool = c("192.168.0.0/16");
        assert_eq!(pool.slice(20, 0), Some(c("192.168.0.0/20")));
        assert_eq!(pool.slice(20, 15), Some(c("192.168.240.0/20")));
        assert_eq!(pool.slice(20, 16), None);
        assert_eq!(pool.slice(8, 0), None);
        assert_eq!(c("172.20.0.0/14").slice(16, 3), Some(c("172.23.0.0/16")));
    }
}
