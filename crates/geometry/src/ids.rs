//! BIMCraft owns element identities. The editor keeps its own change journal because
//! the entries also cover project layers, object variants and imported geometry.

pub use bimcraft_core::ids::{CHUNK, FIRST_ID, Guid, Id, LINKED, unset};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

pub fn chunk_of(id: Id) -> Id {
    id / CHUNK
}

pub fn bucket(g: &Guid) -> u16 {
    (g.as_u128() >> 116) as u16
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
