use openarchistudio_core::engine::Session;
use openarchistudio_core::export::Ctx;
use openarchistudio_core::export::Format;
use openarchistudio_core::export::Kind;
use openarchistudio_core::export::Options;
use openarchistudio_core::export::Prepared;
use openarchistudio_core::export::Takes;
use openarchistudio_core::export::formats::mesh::*;
use openarchistudio_core::export::prepare;
use std::sync::Arc;

/// A box of walls 8 m by 6 m, 3 m high (the default level's), as the project to write.
fn walls() -> Vec<Prepared> {
    let mut s = Session::new();
    s.script(r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}"#).unwrap();
    let m = s.model.clone();
    vec![prepare(&m, &m, None, Takes::Model).unwrap()]
}

#[test]
fn obj_holds_an_object_each_element_in_metres_y_up() {
    let items = walls();
    assert_eq!(items[0].kind, Kind::Project);
    let out = Obj.write(&items, &Options::default(), &Ctx::quiet()).unwrap();
    let text = String::from_utf8(out[0].bytes.clone()).unwrap();
    assert_eq!(text.lines().filter(|l| l.starts_with("o ")).count(), 4, "a wall each");
    assert!(text.lines().any(|l| l.starts_with("o 1") && l.ends_with("_wall")), "named by id and category");
    let vs: Vec<[f64; 6]> = text
        .lines()
        .filter_map(|l| l.strip_prefix("v "))
        .map(|l| {
            let n: Vec<f64> = l.split(' ').map(|x| x.parse().unwrap()).collect();
            [n[0], n[1], n[2], n[3], n[4], n[5]]
        })
        .collect();
    // Up is y: the walls stand from 0 to 3 m; north is -z; the colours are 0 to 1.
    let top = vs.iter().map(|v| v[1]).fold(f64::MIN, f64::max);
    assert!((top - 3.0).abs() < 1e-3, "{top}");
    assert!(vs.iter().any(|v| (v[2] + 6.0).abs() < 0.2), "the north wall at z = -6 m");
    assert!(vs.iter().all(|v| v[3..].iter().all(|c| (0.0..=1.0).contains(c))));
    // Every face names corners and normals that are there.
    let (nv, nn) = (vs.len(), text.lines().filter(|l| l.starts_with("vn ")).count());
    for f in text.lines().filter_map(|l| l.strip_prefix("f ")) {
        for corner in f.split(' ') {
            let (v, n) = corner.split_once("//").unwrap();
            assert!((1..=nv).contains(&v.parse().unwrap()) && (1..=nn).contains(&n.parse().unwrap()), "{corner}");
        }
    }
}

#[test]
fn stl_is_binary_in_millimetres_its_count_its_size() {
    let out = Stl.write(&walls(), &Options::default(), &Ctx::quiet()).unwrap();
    let b = &out[0].bytes;
    assert!(!b.starts_with(b"solid"));
    let n = u32::from_le_bytes([b[80], b[81], b[82], b[83]]) as usize;
    assert!(n >= 4 * 12, "{n} triangles: a wall's box at least each");
    assert_eq!(b.len(), 84 + 50 * n);
    // Every normal unit, every corner within the box, millimetres and z up.
    for t in b[84..].as_chunks::<50>().0 {
        let f: Vec<f32> = t[..48].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
        assert!(((f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt() - 1.0).abs() < 1e-4);
        for p in f[3..].as_chunks::<3>().0 {
            assert!((-500.0..=8500.0).contains(&p[0]) && (-500.0..=6500.0).contains(&p[1]) && (-1.0..=3001.0).contains(&p[2]), "{p:?}");
        }
    }
}

#[test]
fn nothing_to_show_or_a_stop_says_so() {
    let empty = Arc::new(Session::new().model.as_ref().clone());
    let items = vec![prepare(&empty, &empty, None, Takes::Model).unwrap()];
    for f in [&Obj as &dyn Format, &Stl] {
        assert!(f.write(&items, &Options::default(), &Ctx::quiet()).unwrap_err().contains("nothing to export"));
        let stop = Ctx { cancelled: &|| true, progress: &|_, _, _| {} };
        assert_eq!(f.write(&walls(), &Options::default(), &stop).unwrap_err(), "cancelled");
    }
}
