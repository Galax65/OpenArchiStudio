//! Directed solid operations in the ROF database. The operation and the
//! operator's extrusion are separate fields, unlike the public API enum.
use crate::{Compatibility, Data, Id, Progress, Result, native_guid, require};
use openarchistudio_core::ids::Guid;
use openarchistudio_core::model::Model;
use openarchistudio_core::solid_operations::{self, Kind, Operation, Surface};
use std::collections::BTreeMap;

const PAIR: Id = 0x2068236876e18c4ebe39d5d56a7a71c0;

pub(super) fn read(record: Data<'_>) -> Result<(Guid, Operation)> {
    require(record.0.len() == 144 && record.int(35)? == 45, "unsupported solid operation layout")?;
    require(record.short(39)? == 2 && record.short(41)? == 3 && record.byte(43)? == 0, "unsupported solid operation version or flags")?;
    require(
        record.int(84)? == 56
            && record.short(88)? == 1
            && record.byte(90)? == 4
            && record.id(91)? == PAIR
            && record.int(107)? == 2
            && record.byte(143)? == 0,
        "invalid solid operation reference pair",
    )?;
    let target = native_guid(record.id(111)?);
    let operator = native_guid(record.id(127)?);
    require(target != operator, "a solid operation cannot reference itself")?;

    // The direction of an unswept operator is unused. For a sweep require
    // the complete vertical unit vector, not just the sign of its Z value.
    let operation = match (record.int(52)?, record.int(56)?) {
        (1, 1) => Kind::Subtract,
        (1, 2) => Kind::Intersect,
        (3, 1) if record.real(60)? == 0. && record.real(68)? == 0. => match record.real(76)? {
            1. => Kind::SubtractUp,
            -1. => Kind::SubtractDown,
            _ => return Err("unsupported solid operation extrusion direction".into()),
        },
        (3, 1) => return Err("non-vertical solid operation extrusion".into()),
        (3, 2) => return Err("intersection with an extruded operator is unsupported".into()),
        _ => return Err("unsupported solid operation mode or flags".into()),
    };
    // The verified layouts have no transfer of the operator's attributes.
    // In particular, the value at 56 is not the API's surface bit mask.
    Ok((target, Operation { operator, operation, surface: Surface::Target }))
}

/// Keep the specialized cuts in their native elements. Other supported
/// combinations require actual evaluable volumes on both sides.
#[derive(Default)]
pub(super) struct Pending(BTreeMap<Guid, Vec<(Id, Operation)>>);

impl Pending {
    pub(super) fn add(&mut self, id: Id, target: Guid, operation: Operation) {
        self.0.entry(target).or_default().push((id, operation));
    }

    fn append(&self, m: &mut Model) {
        for (&target, records) in &self.0 {
            m.solid_operations.entry(target).or_default().extend(records.iter().map(|&(_, op)| op));
        }
    }

    fn reject(&self, report: &mut Compatibility, why: &str) {
        for &(id, _) in self.0.values().flatten() {
            report.partial(id, why);
        }
    }

    pub(super) fn install(mut self, m: &mut Model, progress: &Progress, report: &mut Compatibility) -> Result<()> {
        if self.0.is_empty() {
            return Ok(());
        }
        progress.check()?;
        let before = m.solid_operations.clone();
        self.append(m);
        let Err(why) = solid_operations::check(m) else { return Ok(()) };
        m.solid_operations = before.clone();
        if self.0.len() == 1 || self.0.values().map(Vec::len).sum::<usize>() > solid_operations::MAX_LINKS {
            self.reject(report, &why);
            return Ok(());
        }

        // A bad operation must not discard an unrelated target. Retry whole
        // connected components so that neither half of a cycle can survive.
        // Include legacy dependencies and avoid rechecking successful groups
        // after each retry.
        let mut edges = BTreeMap::<Guid, Vec<Guid>>::new();
        let mut connect = |a, b| {
            edges.entry(a).or_default().push(b);
            edges.entry(b).or_default().push(a);
        };
        for link in solid_operations::links(m) {
            connect(m.guid(link.target), m.guid(link.operator));
        }
        for (&target, records) in &self.0 {
            for &(_, op) in records {
                connect(target, op.operator);
            }
        }
        let mut accepted = Self::default();
        while let Some(&first) = self.0.keys().next() {
            progress.check()?;
            let mut group = Self::default();
            let mut visit = vec![first];
            while let Some(guid) = visit.pop() {
                if let Some(neighbors) = edges.remove(&guid) {
                    visit.extend(neighbors);
                }
                if let Some(records) = self.0.remove(&guid) {
                    group.0.insert(guid, records);
                }
            }
            group.append(m);
            match solid_operations::check(m) {
                Ok(()) => accepted.0.append(&mut group.0),
                Err(reason) => group.reject(report, &reason),
            }
            m.solid_operations = before.clone();
        }
        accepted.append(m);
        if let Err(reason) = solid_operations::check(m) {
            m.solid_operations = before;
            accepted.reject(report, &reason);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Session, json};

    fn record(mode: u32, kind: u32, dir: f64, target: Guid, operator: Guid) -> [u8; 144] {
        let mut bytes = [0; 144];
        bytes[35] = 45;
        bytes[39] = 2;
        bytes[41] = 3;
        bytes[52..56].copy_from_slice(&mode.to_le_bytes());
        bytes[56..60].copy_from_slice(&kind.to_le_bytes());
        bytes[76..84].copy_from_slice(&dir.to_le_bytes());
        bytes[84] = 56;
        bytes[88] = 1;
        bytes[90] = 4;
        bytes[91..107].copy_from_slice(&PAIR.to_be_bytes());
        bytes[107] = 2;
        for (start, guid) in [(111, target), (127, operator)] {
            // Converting the first three GUID fields twice restores their byte order.
            bytes[start..start + 16].copy_from_slice(&native_guid(guid.as_u128()).as_u128().to_be_bytes());
        }
        bytes
    }

    #[test]
    fn pln_solid_record_separates_extrusion_from_operation_and_preserves_endpoints() {
        let (target, operator) = (Guid::new(), Guid::new());
        for (mode, kind, z, operation) in [
            (1, 1, 0., Kind::Subtract),
            (1, 1, -1., Kind::Subtract),
            (3, 1, 1., Kind::SubtractUp),
            (3, 1, -1., Kind::SubtractDown),
            (1, 2, 1., Kind::Intersect),
        ] {
            let raw = record(mode, kind, z, target, operator);
            assert_eq!(read(Data(&raw)).unwrap(), (target, Operation { operator, operation, surface: Surface::Target }));
        }
    }

    #[test]
    fn pln_solid_record_rejects_unknown_flags_directions_and_broken_pairs() {
        let (a, b) = (Guid::new(), Guid::new());
        for (mode, kind, z) in [(0, 1, 0.), (5, 1, 0.), (1, 3, 0.), (3, 2, 1.), (3, 1, 0.), (3, 1, f64::NAN)] {
            assert!(read(Data(&record(mode, kind, z, a, b))).is_err());
        }
        assert!(read(Data(&record(1, 1, 0., a, a))).is_err());
        let raw = record(3, 1, -1., a, b);
        assert!(read(Data(&raw[..143])).is_err());
        for byte in [35, 39, 43, 67, 75, 84, 88, 90, 91, 107, 143] {
            let mut changed = raw;
            changed[byte] ^= 1;
            assert!(read(Data(&changed)).is_err(), "offset {byte}");
        }
    }

    fn column(session: &mut Session, x: i32) -> Guid {
        let reply = session.execute("column", &json!({"at": [x, 500], "height": 2500})).unwrap();
        session.model.guid(reply["id"].as_u64().unwrap())
    }

    #[test]
    fn pln_solid_associations_keep_independent_bodies_when_a_cycle_is_rejected() {
        let mut s = Session::new();
        let [a, b, tool] = [4000, 5000, 750].map(|x| column(&mut s, x));
        let slab = s.execute("floor", &json!({"boundary":[[0,0],[3000,0],[3000,2000],[0,2000]],"offset":1200})).unwrap();
        let id = slab["id"].as_u64().unwrap();
        let target = s.model.guid(id);
        let initial = s.model.volume(id).unwrap();
        let mut ops = Pending::default();
        for (key, source) in [(1, record(1, 1, 0., a, b)), (2, record(1, 1, 0., b, a)), (3, record(1, 2, 0., target, tool))] {
            let (g, operation) = read(Data(&source)).unwrap();
            ops.add(key, g, operation);
        }
        let mut report = Compatibility::default();
        ops.install(s.model_mut(), &Progress::new(), &mut report).unwrap();
        assert_eq!(report.partial.values().map(Vec::len).sum::<usize>(), 2);
        assert_eq!(s.model.solid_operations.len(), 1);
        let link = solid_operations::assigned(&s.model, id);
        assert_eq!(link.len(), 1);
        assert_eq!(link[0].operation, Kind::Intersect);
        let volume = s.model.volume(id).unwrap();
        assert!(volume > 0. && volume < initial);
        s.model.check().unwrap();
    }
}
