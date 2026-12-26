mod command {
    use openarchistudio_core::engine::Session;
    use serde_json::Value;
    use serde_json::json;

    fn run(s: &mut Session, p: Value) -> Value {
        match s.execute("demand", &p) {
            Ok(r) => r,
            Err(e) => panic!("{p}: {e}"),
        }
    }

    #[test]
    fn demand_frames_a_cooperative_unit_from_the_data() {
        let mut s = Session::new();
        let r = run(&mut s, json!({"utility": "FECOERGS", "installed_kw": 20, "demand_kva": 25}));
        assert_eq!(r["system"], "127/220");
        assert_eq!(r["category"]["name"], "C4");
        assert_eq!(r["category"]["breaker_a"], json!([63.0, 70.0]));
        assert_eq!(r["category"]["columns"]["entry_mm2"], 25);
        assert!(r["columns"]["entry_mm2"].as_str().is_some_and(|t| t.contains("copper")), "{r}");
        assert!(r["source"].as_str().is_some_and(|t| t.contains("REGD 035.01.06")), "{r}");
        assert!(r["table"].as_str().is_some_and(|t| t.contains("page 68")), "{r}");
        let r = run(&mut s, json!({"utility": "FECOERGS", "installed_kw": 20}));
        assert_eq!(r["category"], Value::Null);
        assert!(r["category_note"].as_str().is_some_and(|t| t.contains("C1") && t.contains("demand_kva")), "{r}");
    }

    #[test]
    fn a_member_is_named_by_itself_and_cites_its_own_change() {
        let mut s = Session::new();
        let r = run(&mut s, json!({"utility": "Coprel", "system": "220/380", "installed_kw": 70, "demand_kva": 70}));
        assert_eq!((r["utility"].as_str(), r["group"].as_str()), (Some("COPREL"), Some("FECOERGS")));
        assert_eq!(r["category"]["name"], "C18");
        assert_eq!(r["category"]["measurement"], "direct or indirect");
        assert!(r["changed_by"][0].as_str().is_some_and(|t| t.contains("OTD 006.01")), "{r}");
        let r = run(&mut s, json!({"utility": "FECOERGS", "system": "220/380", "installed_kw": 70, "demand_kva": 70}));
        assert_eq!(r["category"]["measurement"], "indirect");
        let r = run(&mut s, json!({"utility": "FECOERGS", "entrance": "metering_centre", "demand_kva": 90}));
        assert_eq!((r["system"].as_str(), r["category"]["name"].as_str()), (Some("220/380"), Some("C22")));
    }

    #[test]
    fn energisas_tabela_16_is_only_for_the_members_its_note_names() {
        let mut s = Session::new();
        let r = run(&mut s, json!({"utility": "EMT", "installed_kw": 3}));
        assert_eq!((r["system"].as_str(), r["category"]["name"].as_str()), (Some("127/220"), Some("M1")));
        for m in ["ETO", "EPB"] {
            // Not given a system: its own table, never Tabela 16.
            let r = run(&mut s, json!({"utility": m, "installed_kw": 3}));
            assert_eq!(r["system"], "220/380", "{m}");
            let e = s.execute("demand", &json!({"utility": m, "system": "127/220", "installed_kw": 3})).unwrap_err();
            assert!(e.contains("Tabela 16") && e.contains("EAC, EMR, EMS, EMT, ERO, ESE, ESS") && e.contains("220/380"), "{e}");
        }
        // The group itself, no member named, still reads either.
        let r = run(&mut s, json!({"utility": "ENERGISA", "installed_kw": 3}));
        assert_eq!(r["system"], "127/220");
    }

    #[test]
    fn what_a_data_utility_does_not_take_is_refused() {
        let mut s = Session::new();
        for p in [
            json!({"utility": "FECOERGS"}),
            json!({"utility": "FECOERGS", "installed_kw": -1}),
            json!({"utility": "FECOERGS", "installed_kw": f64::MAX}),
            json!({"utility": "FECOERGS", "installed_kw": 5, "system": "127/254"}),
            json!({"utility": "FECOERGS", "installed_kw": 5, "entrance": "collective"}),
            json!({"utility": "FECOERGS", "installed_kw": 5, "phases": 4}),
            json!({"utility": "FECOERGS", "installed_kw": 5, "area": 40}),
            json!({"utility": "HIDROPAN", "installed_kw": 5, "system": "127/220"}),
            json!({"utility": "CPFL", "entrance": "individual"}),
        ] {
            assert!(s.execute("demand", &p).is_err(), "{p}");
        }
    }
}
