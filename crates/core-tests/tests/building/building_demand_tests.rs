//! A building's demand by each method of OpenArchiStudio's electrical codes, against the standards' own examples and worked by hand, and
//! the data itself: every table sourced, in order, and the tables the standards share alike.

mod command {
    use openarchistudio_core::engine::Session;
    use serde_json::Value;
    use serde_json::json;

    fn run(s: &mut Session, p: Value) -> Value {
        s.execute("building_demand", &p).unwrap_or_else(|e| panic!("building_demand {p}: {e}"))
    }

    #[test]
    fn a_building_comes_back_with_its_terms_its_entrance_and_its_sources() {
        let mut s = Session::new();
        let r = run(
            &mut s,
            json!({"utility": "CELESC", "dwellings": [{"count": 20, "area": 100}, {"count": 16, "area": 80}],
                   "common": {"lighting": 14, "outlets": 5}, "special": 7}),
        );
        assert_eq!(r["standard"], "CELESC N-321.0003");
        assert_eq!(r["unit"], "kVA");
        assert_eq!(r["dwellings"], 36);
        assert_eq!(r["diversity"], 27.1);
        assert_eq!(r["demand"], 88.04);
        assert_eq!(r["terms"]["common"], 16.0);
        assert_eq!(r["entrance"]["breaker_a"], 150.0);
        assert!(r["sources"].as_array().is_some_and(|a| a.iter().any(|t| t.as_str().is_some_and(|t| t.contains("Tabela 11")))), "{r}");
        assert!(r["not_covered"].as_array().is_some_and(|a| !a.is_empty()), "{r}");
        assert_eq!(openarchistudio_core::engine::find("building_demand").map(|c| c.undoable), Some(false));
    }

    #[test]
    fn a_standard_is_named_by_itself_too_and_errata_are_said() {
        let mut s = Session::new();
        let r = run(&mut s, json!({"standard": "CEMIG ND-5.2", "dwellings": [{"count": 51, "area": 60}]}));
        assert_eq!(r["diversity"], 35.9);
        assert_eq!(r["errata"][0]["printed"], 31.9);
        let r = run(&mut s, json!({"standard": "CEMIG ND-5.2", "dwellings": [{"count": 51, "area": 60}], "as_printed": true}));
        assert_eq!(r["diversity"], 31.9);
        assert_eq!(r["errata"], json!([]));
        let r = run(
            &mut s,
            json!({"standard": "ITC-BT-10", "dwellings": [{"count": 30, "grade": "basic"}], "premises": {"garage_forced": 500}}),
        );
        assert_eq!((r["unit"].as_str(), r["demand"].as_f64()), (Some("kW"), Some(123.85)));
        assert_eq!(r["entrance"], Value::Null);
        assert_eq!(r["coefficient"], Value::Null, "an equivalent count has no coefficient");
        let r = run(&mut s, json!({"standard": "RTIEBT 803.2.4.3", "dwellings": [{"count": 20, "grade": "2-6 rooms"}]}));
        assert_eq!((r["coefficient"].as_f64(), r["diversity"].as_f64(), r["demand"].as_f64()), (Some(0.43), Some(8.6), Some(59.34)));
    }

    #[test]
    fn hostile_input_is_refused() {
        let mut s = Session::new();
        let ok = json!([{"count": 10, "area": 80}]);
        for p in [
            json!([]),
            json!({}),
            json!({"dwellings": ok.clone()}),
            json!({"utility": "COPEL", "dwellings": ok.clone()}),
            json!({"utility": 5, "dwellings": ok.clone()}),
            json!({"utility": "CELESC", "standard": "CEMIG ND-5.2", "dwellings": ok.clone()}),
            json!({"utility": "CELESC"}),
            json!({"utility": "CELESC", "dwellings": []}),
            json!({"utility": "CELESC", "dwellings": 5}),
            json!({"utility": "CELESC", "dwellings": [5]}),
            json!({"utility": "CELESC", "dwellings": [{"count": 0, "area": 80}]}),
            json!({"utility": "CELESC", "dwellings": [{"count": -1, "area": 80}]}),
            json!({"utility": "CELESC", "dwellings": [{"count": 1.5, "area": 80}]}),
            json!({"utility": "CELESC", "dwellings": [{"count": 4294967295u64, "area": 80}, {"count": 10, "area": 80}]}),
            json!({"utility": "CELESC", "dwellings": [{"count": 10, "area": -80}]}),
            json!({"utility": "CELESC", "dwellings": [{"count": 10, "area": 1e300}]}),
            json!({"utility": "CELESC", "dwellings": [{"count": 10, "area": "big"}]}),
            json!({"utility": "CELESC", "dwellings": [{"count": 10, "area": 80, "floors": 3}]}),
            json!({"utility": "CELESC", "dwellings": [{"count": 10, "area": 80, "grade": "basic"}]}),
            json!({"utility": "CELESC", "dwellings": ok.clone(), "common": {"lighting": -1}}),
            json!({"utility": "CELESC", "dwellings": ok.clone(), "common": {"lighting": "x"}}),
            json!({"utility": "CELESC", "dwellings": ok.clone(), "common": [1]}),
            json!({"utility": "CELESC", "dwellings": ok.clone(), "special": -5}),
            json!({"utility": "CELESC", "dwellings": ok.clone(), "special": 1e300}),
            json!({"utility": "CELESC", "dwellings": ok.clone(), "commercial": "x"}),
            json!({"utility": "CELESC", "dwellings": ok.clone(), "premises": {"commercial": 20}}),
            json!({"utility": "CELESC", "dwellings": ok.clone(), "as_printed": "yes"}),
            json!({"utility": "CELESC", "dwellings": ok.clone(), "units": 1}),
        ] {
            assert!(s.execute("building_demand", &p).is_err(), "{p}");
        }
    }
}
