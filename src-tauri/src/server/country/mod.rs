//! The country of an internet address, looked up in a list that comes with the app: no address is
//! sent anywhere. `update.py` makes the list new.

use flate2::read::GzDecoder;
use std::io::Read;
use std::net::IpAddr;
use std::sync::OnceLock;

static PACKED: &[u8] = include_bytes!("countries.gz");
const NOBODY: &str = "ZZ";

/// Where each range starts, sorted, and the country of each. A range ends where the next one starts.
struct Ranges {
    starts: Vec<u64>,
    countries: String,
}

impl Ranges {
    /// Takes one list off the front of `data`; `width` is the bytes of a start.
    fn read(data: &mut &[u8], width: usize) -> Option<Self> {
        let mut take = |bytes: usize| data.split_off(..bytes);
        let count = u32::from_be_bytes(take(4)?.try_into().ok()?) as usize;
        let number = |bytes: &[u8]| bytes.iter().fold(0, |sum, byte| sum << 8 | u64::from(*byte));
        let starts = take(count * width)?.chunks(width).map(number).collect();
        let countries = String::from_utf8(take(count * 2)?.to_vec()).ok()?;
        Some(Self { starts, countries })
    }

    fn at(&self, address: u64) -> Option<&str> {
        let index = self.starts.partition_point(|start| *start <= address).checked_sub(1)?;
        self.countries.get(index * 2..index * 2 + 2).filter(|country| *country != NOBODY)
    }
}

fn lists() -> Option<&'static (Ranges, Ranges)> {
    static LISTS: OnceLock<Option<(Ranges, Ranges)>> = OnceLock::new();
    LISTS
        .get_or_init(|| {
            let mut data = Vec::new();
            GzDecoder::new(PACKED).read_to_end(&mut data).ok()?;
            let mut rest = data.as_slice();
            Some((Ranges::read(&mut rest, 4)?, Ranges::read(&mut rest, 8)?))
        })
        .as_ref()
}

/// Two letters (`AL`). None for a private address, a host name, and what the list does not know.
pub fn of(address: &str) -> Option<String> {
    let (v4, v6) = lists()?;
    match address.parse::<IpAddr>().ok()?.to_canonical() {
        IpAddr::V4(ip) => v4.at(u32::from(ip).into()),
        IpAddr::V6(ip) => v6.at((u128::from(ip) >> 64) as u64),
    }
    .map(str::to_string)
}

#[cfg(test)]
#[path = "../../../tests/unit/server/country.rs"]
mod tests;
