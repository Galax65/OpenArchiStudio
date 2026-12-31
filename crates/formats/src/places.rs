//! Offline country and city search and the survey systems suggested for each place.
pub use bimcraft_core::places::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_reads_and_folds() {
        assert_eq!(fold("São Paulo"), "sao paulo");
        assert_eq!(fold("Zürich, Straße"), "zurich  strasse");
        assert!(find("", 5).is_empty() && find("12345", 5).is_empty());

        let countries = find("Brésil", 1);
        assert_eq!(countries[0].kind, Kind::Country);
        assert_eq!(countries[0].iso, "BR");
        let cities = find("sao paulo brasil", 1);
        assert_eq!(cities[0].kind, Kind::City);
        assert_eq!(cities[0].label(), "São Paulo, Brazil");
        let system = &systems(&cities[0])[0];
        assert_eq!(system.info.code, 31983);
        assert_eq!(cities[0].json()["systems"][0]["why"], system.why);
    }

    #[test]
    fn every_country_s_systems_are_known() {
        // A pattern or a code this version's dataset doesn't name would be left out quietly: none is.
        for (iso, lon, lat, first) in [
            ("BR", -46.6, -23.5, "SIRGAS 2000 / UTM zone 23S"),
            ("AR", -58.4, -34.6, "POSGAR 2007 / Argentina 6"),
            ("MX", -99.1, 19.4, "Mexico ITRF2008 / UTM zone 14N"),
            ("US", -74.0, 40.7, "NAD83(2011) / UTM zone 18N"),
            ("CA", -79.4, 43.7, "NAD83(CSRS) / UTM zone 17N"),
            ("AU", 151.2, -33.9, "GDA2020 / MGA zone 56"),
            ("JP", 139.7, 35.7, "JGD2011 / UTM zone 54N"),
            ("CN", 116.4, 39.9, "CGCS2000 / 3-degree Gauss-Kruger CM 117E"),
            ("ZA", 28.0, -26.2, "Hartebeesthoek94 / Lo29"),
            ("DE", 13.4, 52.5, "ETRS89 / UTM zone 33N"),
            ("GB", -0.1, 51.5, "OSGB 1936 / British National Grid"),
        ] {
            let s = systems_at(iso, "", lon, lat);
            assert_eq!(s.first().map(|s| s.info.name.as_str()), Some(first), "{iso}: {s:?}");
            assert!(s.last().is_some_and(|s| s.info.name.starts_with("WGS 84 / UTM zone")), "{iso}: {s:?}");
        }
        for (iso, codes) in [
            ("GB", &[27700][..]),
            ("IE", &[2157, 29903]),
            ("NL", &[28992]),
            ("FR", &[2154, 27572]),
            ("CH", &[2056, 21781]),
            ("BE", &[3812, 31370]),
            ("PT", &[3763]),
            ("PL", &[2180]),
            ("SE", &[3006, 3021]),
            ("FI", &[3067]),
            ("CZ", &[5514]),
            ("AT", &[31287]),
            ("IT", &[6875, 3003]),
            ("GR", &[2100]),
            ("HU", &[23700]),
            ("IS", &[3057]),
            ("EE", &[3301]),
            ("LT", &[3346]),
            ("LV", &[3059]),
            ("SI", &[3794]),
            ("HR", &[3765]),
            ("NZ", &[2193]),
            ("CO", &[3116]),
        ] {
            let suggestions = systems_at(iso, "", 0.0, 0.0);
            for code in codes {
                assert!(suggestions.iter().any(|s| s.info.code == *code), "{iso} lacks EPSG {code}");
            }
        }
    }

    #[test]
    fn systems_near_proposes_local_and_utm() {
        let leuven = systems_near(4.7, 50.88);
        assert!(leuven.iter().any(|s| s.info.code == 3812), "expected Belgian Lambert 2008: {leuven:?}");
        assert!(leuven.last().is_some_and(|s| s.info.name.starts_with("WGS 84 / UTM zone 31N")));

        let ocean = systems_near(-30.0, 0.0);
        assert_eq!(ocean.len(), 1);
        assert!(ocean[0].info.name.starts_with("WGS 84 / UTM zone 26N"));
    }
}
