//! What `ids` has for the crates below `openarchistudio-model`, which holds the rest of it.

use serde::Deserialize;
use serde::Deserializer;
use serde::Serialize;
use serde::Serializer;
use serde::de;
use serde::de::Visitor;
use std::collections::BTreeSet;
use std::fmt;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

pub type Id = u64;

/// The first id a project gives: ids have six digits, and more once a project has made 900 000 elements.
pub const FIRST_ID: Id = 100_000;

/// Where the ids of linked elements begin, in the model the views draw ([`crate::link::seen`]): past any a project makes.
pub const LINKED: Id = 100_000_000;

/// An element's GUID: 128 bits, random (a version 4 UUID), written `xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx`. One whose top
/// half is zero, which a random one never is, stands for the element with the id in its bottom half, until resolved.
/// Its default, the nil GUID, points at nothing: [`Model::check`](crate::model::Model::check) says so.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Guid(u128);

impl Guid {
    /// A new GUID, from the system's random numbers (and, should they fail, the clock, the process and a count, mixed).
    #[allow(clippy::new_without_default)]
    pub fn new() -> Guid {
        let mut b = [0u8; 16];
        if getrandom::fill(&mut b).is_err() {
            static COUNT: AtomicU64 = AtomicU64::new(0);
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let hi = crate::model::mix(nanos ^ u64::from(std::process::id()).rotate_left(32));
            let lo = crate::model::mix(hi ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            b = ((u128::from(hi) << 64) | u128::from(lo)).to_be_bytes();
        }
        // Version 4, variant 10.
        b[6] = (b[6] & 0x0F) | 0x40;
        b[8] = (b[8] & 0x3F) | 0x80;
        Guid(u128::from_be_bytes(b))
    }

    /// The GUID `seed` and `n` make, the same every time: for what a file reads in that the file gives none.
    pub fn seeded(seed: u64, n: u64) -> Guid {
        let hi = crate::model::mix(seed ^ crate::model::mix(n));
        let lo = crate::model::mix(hi ^ n.rotate_left(29));
        let mut b = ((u128::from(hi) << 64) | u128::from(lo)).to_be_bytes();
        b[6] = (b[6] & 0x0F) | 0x40;
        b[8] = (b[8] & 0x3F) | 0x80;
        Guid(u128::from_be_bytes(b))
    }

    /// The element whose id is `id`, until the model puts its GUID in its place.
    pub const fn of_id(id: Id) -> Guid {
        Guid(id as u128)
    }

    /// The id it stands for, if it isn't a GUID yet.
    pub fn pending(self) -> Option<Id> {
        (self.0 >> 64 == 0).then_some(self.0 as u64)
    }

    /// Whether it is the nil GUID: what a part not yet given one holds.
    pub fn is_nil(&self) -> bool {
        self.0 == 0
    }

    pub const fn from_u128(n: u128) -> Guid {
        Guid(n)
    }

    pub const fn as_u128(self) -> u128 {
        self.0
    }

    /// `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` in either case, braces or not; or digits, an id.
    pub fn parse(s: &str) -> Option<Guid> {
        let s = s.trim();
        if !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit()) {
            return s.parse().ok().map(Guid::of_id);
        }
        let s = s.strip_prefix('{').and_then(|s| s.strip_suffix('}')).unwrap_or(s);
        let groups: Vec<&str> = s.split('-').collect();
        if groups.iter().map(|g| g.len()).collect::<Vec<_>>() != [8, 4, 4, 4, 12] {
            return None;
        }
        let hex: String = groups.concat();
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u128::from_str_radix(&hex, 16).ok().map(Guid).filter(|g| g.pending().is_none())
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(id) = self.pending() {
            return write!(f, "{id}");
        }
        let h = format!("{:032x}", self.0);
        write!(f, "{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
    }
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Serialize for Guid {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.pending() {
            Some(id) => s.serialize_u64(id),
            None => s.collect_str(self),
        }
    }
}

impl<'de> Deserialize<'de> for Guid {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Guid, D::Error> {
        struct V;
        impl Visitor<'_> for V {
            type Value = Guid;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an element's GUID, or its id")
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Guid, E> {
                Ok(Guid::of_id(v))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Guid, E> {
                u64::try_from(v).map(Guid::of_id).map_err(|_| E::custom(format!("{v} is not an element id")))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Guid, E> {
                // A whole number JSON wrote with a point.
                if v.fract() == 0.0 && (0.0..9e15).contains(&v) {
                    Ok(Guid::of_id(v as u64))
                } else {
                    Err(E::custom(format!("{v} is not an element id")))
                }
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Guid, E> {
                Guid::parse(v).ok_or_else(|| E::custom(format!("`{v}` is not a GUID (xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx) or an id")))
            }
        }
        d.deserialize_any(V)
    }
}

/// Whether `id` is none yet: what a part not yet given one holds.
pub fn unset(id: &Id) -> bool {
    *id == 0
}

/// Ids a chunk holds: 2^10.
const SHIFT: u32 = 10;

pub const CHUNK: Id = 1 << SHIFT;

pub fn chunk_of(id: Id) -> Id {
    id >> SHIFT
}

pub fn bucket(g: &Guid) -> u16 {
    (g.0 >> 116) as u16
}

/// What changed in an [`Elements`] since it was cloned: elements by id, those from an id on, or everything.
#[derive(Clone, Debug, Default)]
pub struct Journal {
    pub ids: BTreeSet<Id>,
    pub from: Option<Id>,
    pub all: bool,
}

pub fn token() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guid_is_a_version_4_uuid_and_reads_back_as_it_writes() {
        let g = Guid::new();
        let s = g.to_string();
        assert_eq!(s.len(), 36);
        assert_eq!(&s[14..15], "4", "version 4: {s}");
        assert!("89ab".contains(&s[19..20]), "variant 10: {s}");
        assert_eq!(Guid::parse(&s), Some(g));
        assert_eq!(Guid::parse(&s.to_uppercase()), Some(g), "either case");
        assert_eq!(Guid::parse(&format!("{{{s}}}")), Some(g), "braces");
        assert_eq!(serde_json::from_value::<Guid>(serde_json::to_value(g).unwrap()).unwrap(), g);
        assert_ne!(Guid::new(), g, "each is new");
        assert_eq!(g.pending(), None);
        for bad in ["", "x", "00000000-0000-0000-0000-000000000005", "zzzzzzzz-zzzz-zzzz-zzzz-zzzzzzzzzzzz", &s[1..]] {
            assert_eq!(Guid::parse(bad), None, "{bad}");
        }
        assert_eq!(Guid::parse("1234"), Some(Guid::of_id(1234)), "digits are an id");
    }

    #[test]
    fn a_number_where_a_guid_goes_is_the_element_with_that_id_until_resolved() {
        let g: Guid = serde_json::from_value(serde_json::json!(100004)).unwrap();
        assert_eq!(g.pending(), Some(100004));
        assert_eq!(serde_json::to_value(g).unwrap(), serde_json::json!(100004), "it writes as it came");
        assert!(serde_json::from_value::<Guid>(serde_json::json!(-3)).is_err());
        assert!(serde_json::from_value::<Guid>(serde_json::json!(2.5)).is_err());
        assert!(serde_json::from_value::<Guid>(serde_json::json!([1])).is_err());
    }
}
