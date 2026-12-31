//! Natural Earth land rings and borders for the offline map.
pub use bimcraft_core::world::{Line, lines};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_has_the_continents_and_their_borders_on_the_globe() {
        let all = lines();
        assert!(all.iter().filter(|l| l.land).count() > 100 && all.iter().any(|l| !l.land), "{}", all.len());
        assert!(all.iter().flat_map(|l| &l.points).all(|(lon, lat)| lon.abs() <= 180.0 && lat.abs() <= 90.0));
        // São Paulo's coast is there: a land point within a degree of 46.3° W, 24° S.
        assert!(
            all.iter().filter(|l| l.land).flat_map(|l| &l.points).any(|(lon, lat)| (lon + 46.3).abs() < 1.0 && (lat + 24.0).abs() < 1.0)
        );
    }
}
