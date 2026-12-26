//! What `view3d` has beside its part in `openarchistudio-drawing`.

pub use openarchistudio_exchange::view3d::*;

pub mod caps;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_geometry_keeps_exact_triangle_order_and_ownership() {
        let m = crate::sample::highrise(3).unwrap();
        assert!(m.elements.len() >= 1000);
        let elements: Vec<_> = m.elements.iter().map(|(&id, e)| (id, e)).collect();
        let triangles = |solids: Vec<Solid>| {
            let mut tris = Vec::new();
            for solid in solids {
                solid.tris(&mut tris);
            }
            tris
        };
        assert_eq!(triangles(solids(&m)), triangles(solids_in(&m, &elements, None)));
    }
}
