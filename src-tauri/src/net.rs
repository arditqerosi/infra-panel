//! A range of IPv4 addresses.

use std::net::Ipv4Addr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Net {
    pub address: Ipv4Addr,
    pub bits: u8,
}

impl Net {
    /// `10.0.0.3/24`; without a length it is one address.
    pub fn parse(text: &str) -> Option<Self> {
        let (address, bits) = text.split_once('/').unwrap_or((text, "32"));
        Some(Self { address: address.parse().ok()?, bits: bits.parse().ok().filter(|bits| *bits <= 32)? })
    }

    /// The whole range that this address is in: `10.0.0.3/24` is in `10.0.0.0/24`.
    pub fn network(&self) -> Net {
        let shift = 32 - u32::from(self.bits);
        Net { address: Ipv4Addr::from(self.start(self.bits).checked_shl(shift).unwrap_or(0)), bits: self.bits }
    }

    /// `255.255.255.0` for a /24.
    pub fn mask(&self) -> Ipv4Addr {
        Ipv4Addr::from(u32::MAX.checked_shl(32 - u32::from(self.bits)).unwrap_or(0))
    }

    pub fn overlaps(&self, other: &Net) -> bool {
        self.contains(other) || other.contains(self)
    }

    fn start(&self, bits: u8) -> u32 {
        u32::from(self.address).checked_shr(32 - u32::from(bits)).unwrap_or(0)
    }

    /// `other` lies in this network, or is the same one.
    pub fn contains(&self, other: &Net) -> bool {
        self.bits <= other.bits && self.start(self.bits) == other.start(self.bits)
    }
}

impl std::fmt::Display for Net {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.address, self.bits)
    }
}

#[cfg(test)]
#[path = "../tests/unit/net.rs"]
mod tests;
