//! Units, project display settings and quantity formatting come from the engine.
pub use bimcraft_core::units::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_are_named_and_read_as_the_units_draw_them() {
        let (m, ft) = (Units::Millimetres, Units::FeetInches);
        assert_eq!(m.scale(100.0), "1 : 100");
        assert_eq!(m.scale(96.0), "1 : 96", "metric names every scale 1 : n");
        for (n, name) in [
            (1.0, "12\" = 1'-0\""),
            (8.0, "1 1/2\" = 1'-0\""),
            (12.0, "1\" = 1'-0\""),
            (16.0, "3/4\" = 1'-0\""),
            (48.0, "1/4\" = 1'-0\""),
            (64.0, "3/16\" = 1'-0\""),
            (96.0, "1/8\" = 1'-0\""),
            (128.0, "3/32\" = 1'-0\""),
            (384.0, "1/32\" = 1'-0\""),
            (120.0, "1\" = 10'-0\""),
            (240.0, "1\" = 20'-0\""),
            (1200.0, "1\" = 100'-0\""),
            (100.0, "1 : 100"),
            (50.0, "1 : 50"),
        ] {
            assert_eq!(ft.scale(n), name, "1 : {n}");
            assert_eq!(ft.parse_scale(name), Some(n), "{name}");
        }
        assert!(Units::Inches.scales().iter().all(|n| !Units::Inches.scale(*n).starts_with("1 :")), "every one offered is named");
        const METRIC_SCALES: [f64; 13] = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 75.0, 100.0, 150.0, 200.0, 250.0, 500.0, 1000.0];
        assert_eq!(Units::Metres.scales(), &METRIC_SCALES);
        // The scales offices draw at most, 1 : 75, 1 : 150 and 1 : 250 with them, from finest to coarsest.
        assert!([75.0, 150.0, 250.0].iter().all(|n| Units::Metres.scales().contains(n)));
        assert!(Units::Metres.scales().windows(2).all(|w| w[0] < w[1]));
        assert_eq!((m.default_scale(), ft.default_scale()), (100.0, 96.0));
        // Typed: n, 1 : n, or the paper's length to the model's.
        assert_eq!(m.parse_scale("75"), Some(75.0));
        assert_eq!(m.parse_scale(" 1 : 250 "), Some(250.0));
        assert_eq!(m.parse_scale("1 mm = 2 m"), Some(2000.0));
        assert_eq!(ft.parse_scale("1/4\" = 1'"), Some(48.0));
        assert_eq!(ft.parse_scale("1\" = 30'"), Some(360.0));
        for bad in ["", "big", "2 : 100", "0", "-5", "1/8\" = 0'", "1 : 0"] {
            assert_eq!(m.parse_scale(bad), None, "{bad}");
        }
    }

    #[test]
    fn lengths_show_in_the_project_units() {
        let shown = |u: Units, mm: f64| u.length(mm);
        assert_eq!(shown(Units::Millimetres, 3000.4), "3000");
        assert_eq!(shown(Units::Centimetres, 3005.0), "300.5");
        assert_eq!(shown(Units::Metres, 2950.0), "2.95");
        assert_eq!(shown(Units::Inches, 3000.0), "118 1/8\"");
        assert_eq!(shown(Units::Inches, 12.7), "1/2\"");
        assert_eq!(shown(Units::Feet, 3000.0), "9.84'");
        assert_eq!(shown(Units::FeetInches, 3000.0), "9'-10 1/8\"");
        assert_eq!(shown(Units::FeetInches, 304.8), "1'-0\"");
        assert_eq!(shown(Units::FeetInches, -457.2), "-1'-6\"");
        assert_eq!(shown(Units::FeetInches, 0.1), "0'-0\"", "no minus on what rounds to nothing");
        assert_eq!(Units::Metres.with_unit(3000.0), "3.00 m");
        assert_eq!(Units::FeetInches.with_unit(3000.0), "9'-10 1/8\"");
        let (ft2, unit) = Units::FeetInches.area(18e6);
        assert_eq!((format!("{ft2:.2}"), unit), ("193.75".to_string(), "ft²"));
    }

    #[test]
    fn a_field_is_filled_with_what_reads_back_as_the_value() {
        // What the units round away is said in mm, so Apply on a field left alone changes nothing.
        assert_eq!(Units::Metres.field(3.0), "3 mm");
        assert_eq!(Units::Metres.field(55.0), "55 mm");
        assert_eq!(Units::Metres.field(-12.5), "-12.5 mm");
        assert_eq!(Units::Centimetres.field(3005.4), "3005.4 mm");
        assert_eq!(Units::Millimetres.field(3.5), "3.5 mm");
        // What they show exactly is shown as drawings show it.
        assert_eq!(Units::Metres.field(2950.0), "2.95");
        assert_eq!(Units::Metres.field(0.0), "0.00");
        assert_eq!(Units::Centimetres.field(3005.0), "300.5");
        assert_eq!(Units::Millimetres.field(3000.0), "3000");
        // Inches and feet round by design, to a sixteenth of an inch and a hundredth of a foot.
        assert_eq!(Units::FeetInches.field(3000.0), "9'-10 1/8\"");
        assert_eq!(Units::Feet.field(3000.0), "9.84'");
        for u in [Units::Millimetres, Units::Centimetres, Units::Metres] {
            for mm in [0.0, 3.0, 55.0, 2950.0, 3213.1, -12.5, 0.0004] {
                assert_eq!(u.parse(&u.field(mm)), Some((mm * 1e3).round() / 1e3 + 0.0), "{u:?} {mm}");
            }
        }
    }

    #[test]
    fn lengths_show_to_the_decimals_a_project_asks_for() {
        assert_eq!(Units::Metres.decimals(), Some(0..=5));
        assert_eq!(Units::Centimetres.decimals(), Some(0..=4));
        assert_eq!(Units::Millimetres.decimals(), Some(0..=3));
        assert_eq!(Units::Feet.decimals(), Some(0..=5));
        assert_eq!((Units::Inches.decimals(), Units::FeetInches.decimals()), (Some(0..=4), Some(0..=4)));
        // None, and the fewest places, are what drawings show; inches and feet-inches keep their sixteenths.
        for u in Units::ALL {
            assert_eq!(u.length_to(2955.5, None), u.length(2955.5), "{u:?}");
            assert_eq!(u.length_to(2955.5, u.fewest()), u.length(2955.5), "{u:?}");
        }
        for u in [Units::Millimetres, Units::Centimetres, Units::Metres, Units::Feet] {
            assert_eq!(u.length_to(2955.5, Some(3)) == u.length(2955.5), u.decimals().is_none(), "{u:?}");
        }
        // A count asked for is shown exactly, trailing zeros too: a centimetre's whole and tenth are 100 and 100.0.
        assert_eq!(Units::Centimetres.length_to(3173.0, Some(0)), "317");
        assert_eq!(Units::Centimetres.length_to(3173.0, Some(1)), "317.3");
        assert_eq!(Units::Centimetres.length_to(1000.0, Some(1)), "100.0");
        assert_eq!(Units::Centimetres.length_to(1000.0, Some(2)), "100.00");
        assert_eq!(Units::Centimetres.length_to(1000.0, None), "100");
        assert_eq!(Units::Metres.length_to(3.0, Some(3)), "0.003");
        assert_eq!(Units::Metres.length_to(55.0, Some(3)), "0.055");
        assert_eq!(Units::Metres.length_to(2950.0, Some(5)), "2.95000");
        assert_eq!(Units::Centimetres.length_to(3005.4, Some(2)), "300.54");
        assert_eq!(Units::Millimetres.length_to(3.5, Some(1)), "3.5");
        assert_eq!(Units::Feet.length_to(3000.0, Some(4)), "9.8425'");
        assert_eq!(Units::Metres.with_unit_to(3.0, Some(3)), "0.003 m");
        assert_eq!(Units::FeetInches.with_unit_to(3000.0, Some(3)), "9'-10 1/8\"");
        // More than the most is the most, and fewer than the fewest the fewest.
        assert_eq!(Units::Metres.length_to(3.0, Some(9)), "0.00300");
        assert_eq!(Units::Metres.length_to(2955.0, Some(0)), "3");
        // A field says what it holds to those places, and in mm when they would not.
        assert_eq!(Units::Metres.field_to(3.0, Some(3)), "0.003");
        assert_eq!(Units::Metres.field_to(3.4, Some(3)), "3.4 mm");
        assert_eq!(Units::Metres.field_to(3.0, None), "3 mm");
    }

    #[test]
    fn typed_lengths_read_in_the_project_units_or_their_own() {
        let read = |u: Units, s: &str| u.parse(s);
        assert_eq!(read(Units::Millimetres, "3000"), Some(3000.0));
        assert_eq!(read(Units::Millimetres, " 3 m"), Some(3000.0));
        assert_eq!(read(Units::Metres, "3.2"), Some(3200.0));
        assert_eq!(read(Units::Metres, "250mm"), Some(250.0));
        assert_eq!(read(Units::Centimetres, "12.5"), Some(125.0));
        assert_eq!(read(Units::FeetInches, "10' 6\""), Some(3200.4));
        assert_eq!(read(Units::FeetInches, "10'-6 1/2\""), Some(3213.1));
        assert_eq!(read(Units::FeetInches, "10"), Some(3048.0), "a number alone is feet");
        assert_eq!(read(Units::FeetInches, "-1'-6\""), Some(-457.2));
        assert_eq!(read(Units::FeetInches, "2.5ft"), Some(762.0));
        assert_eq!(read(Units::Millimetres, "6\""), Some(152.4));
        assert_eq!(read(Units::Inches, "6 1/2"), Some(165.1));
        assert_eq!(read(Units::Inches, "30in"), Some(762.0));
        for bad in ["", "x", "1/0\"", "3 m m", "1e999"] {
            assert_eq!(read(Units::FeetInches, bad), None, "{bad}");
        }
        // What's shown reads back as itself.
        for u in Units::ALL {
            let shown = u.length(3213.1);
            assert!((u.parse(&shown).unwrap() - 3213.1).abs() <= 5.0, "{u:?} {shown}");
        }
    }
}

#[cfg(test)]
mod more_quantity_tests {
    use super::*;

    #[test]
    fn angle_weight_and_ratio_name_their_units() {
        assert_eq!(Units::Metres.angle(30.0), (30.0, "°"));
        assert_eq!(Units::Millimetres.weight(2.5), (2.5, "kg"));
        assert_eq!(Units::Millimetres.ratio(2400.0), (2400.0, "kg/m³"));
        assert_eq!(Units::FeetInches.weight(0.453_592_37).1, "lb");
        assert_eq!(Units::FeetInches.ratio(1.0).1, "lb/ft³");
        assert_eq!(Units::Metres.length_with_unit(3000.0), "3.00 m");
    }
}
