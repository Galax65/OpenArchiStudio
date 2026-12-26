//! CPFL's GED 13 (version 46.0, 19/03/2026) as printed, and its Example 3 worked by hand.

mod command {
    use openarchistudio_core::engine::Session;
    use serde_json::Value;
    use serde_json::json;

    fn run(s: &mut Session, p: Value) -> Value {
        s.execute("demand", &p).unwrap_or_else(|e| panic!("demand {p}: {e}"))
    }

    fn example_3() -> Value {
        json!({
            "utility": "CPFL",
            "area": 180,
            "lighting_points": 12,
            "heaters": [{"w": 6500, "count": 4}, {"w": 3000}, {"w": 1000}],
            "appliances": [{"w": 1500}, {"w": 2000}, {"w": 2500}],
            "air_conditioners": [{"btu": 14000, "count": 2}],
            "motors": [{"cv": 1, "phases": 3, "count": 2}]
        })
    }

    #[test]
    fn the_ged_example_comes_out() {
        let mut s = Session::new();
        let r = run(&mut s, example_3());
        assert_eq!(r["utility"], "CPFL");
        assert!(r["installed_kw"].as_f64().is_some_and(|x| (x - 46.1).abs() < 1e-6), "{r}");
        assert_eq!(r["installed_kw_rounded_up"], 47.0);
        assert!(r["demand_kva"].as_f64().is_some_and(|x| (x - 32.97).abs() < 0.02), "{r}");
        assert_eq!(r["demand_kva_rounded_up"], 33.0);
        assert_eq!(r["category"]["name"], "C3");
        assert_eq!(r["category"]["breaker_a"], 100.0);
        assert_eq!(r["category"]["aluminium_mm2"], 35.0);
        assert!(r["source"].as_str().is_some_and(|x| x.contains("GED 13") && x.contains("46.0")), "{r}");
        assert_eq!(openarchistudio_core::engine::find("demand").map(|c| c.undoable), Some(false));
    }

    #[test]
    fn a_small_load_takes_its_category_from_the_load() {
        let mut s = Session::new();
        let r = run(&mut s, json!({"utility": "CPFL", "area": 40, "lighting_points": 4, "heaters": [{"w": 6500}], "system": "220/380"}));
        // 2400 + 400 + 6500 W: 9.3 kW.
        assert_eq!(r["category"]["name"], "A3");
    }

    #[test]
    fn another_utility_is_refused_and_named() {
        let mut s = Session::new();
        for u in ["Light", "EDP", "xx"] {
            let e = s.execute("demand", &json!({"utility": u, "area": 40})).unwrap_err();
            assert!(e.contains("CPFL") && e.contains("ENEL") && e.contains("CELESC") && e.contains(u), "{e}");
        }
        let e = s.execute("demand", &json!({"area": 40})).unwrap_err();
        assert!(e.contains("utility"), "{e}");
    }

    #[test]
    fn hostile_input_is_refused() {
        let mut s = Session::new();
        let ok = || json!({"utility": "CPFL", "area": 40, "lighting_points": 4});
        let mut bad = vec![json!([]), json!({}), json!({"utility": 5})];
        for (k, v) in [
            ("area", json!(-1)),
            ("area", json!("x")),
            ("area", json!(1e300)),
            ("outlets", json!(-1)),
            ("lighting_points", json!(1e10)),
            ("lighting_points", json!(-2)),
            ("system", json!("110")),
            ("building", json!("castle")),
            ("heaters", json!(5)),
            ("heaters", json!([5])),
            ("heaters", json!([{"w": -1}])),
            ("heaters", json!([{"w": 1e300}])),
            ("heaters", json!([{"w": 100, "count": 1e9}])),
            ("heaters", json!([{"w": 100, "colour": 1}])),
            ("air_conditioners", json!([{"btu": 13000}])),
            ("air_conditioners", json!([{}])),
            ("motors", json!([{"cv": 2.5, "phases": 3}])),
            ("motors", json!([{"cv": 1, "phases": 2}])),
            ("motors", json!([{}])),
            ("special", json!([{"kind": "laser", "kw": 1}])),
            ("special", json!([{"kind": "xray"}])),
            ("units", json!(1)),
        ] {
            let mut p = ok();
            p[k] = v;
            bad.push(p);
        }
        for p in bad {
            assert!(s.execute("demand", &p).is_err(), "{p}");
        }
    }
}

mod enel {
    use openarchistudio_core::engine::Session;
    use serde_json::Value;
    use serde_json::json;

    fn run(s: &mut Session, p: Value) -> Value {
        s.execute("demand", &p).unwrap_or_else(|e| panic!("demand {p}: {e}"))
    }

    #[test]
    fn an_aerial_supply_is_framed_by_its_installed_load() {
        let mut s = Session::new();
        let r = run(&mut s, json!({"utility": "ENEL", "network": "aerial", "installed_kw": 26, "phases": 3}));
        assert_eq!(r["utility"], "ENEL");
        assert_eq!(r["category"]["name"], "C4", "{r}");
        assert_eq!(r["category"]["breaker_a"], 80.0);
        assert_eq!(r["category"]["entry_mm2"], json!({"phase": 25.0, "neutral": 25.0}));
        assert_eq!(r["category"]["available_kw"], Value::Null, "version 02 prints no power made available");
        assert!(r["source"].as_str().is_some_and(|x| x.contains("GRI-0017") && x.contains("06/03/2025")), "{r}");
        assert_eq!(r["demand_kva"], Value::Null, "the ET leaves the demand to the designer");
        assert!(r["demand_note"].as_str().is_some_and(|x| x.contains("note 11")), "{r}");
        assert_eq!(openarchistudio_core::engine::find("demand").map(|c| c.undoable), Some(false));
    }

    #[test]
    fn an_underground_supply_has_its_own_annex() {
        let mut s = Session::new();
        let r = run(&mut s, json!({"utility": "ENEL", "network": "underground", "installed_kw": 40}));
        assert_eq!(r["category"]["name"], "C3");
        assert_eq!(r["category"]["measurement"], "indirect");
        assert_eq!(r["annex"], "D");
    }

    #[test]
    fn the_designers_demand_is_carried_and_never_worked_out() {
        let mut s = Session::new();
        let r = run(&mut s, json!({"utility": "ENEL", "network": "aerial", "installed_kw": 10, "demand_kva": 7.5}));
        assert_eq!(r["demand_kva"], 7.5);
    }

    #[test]
    fn two_candidates_are_both_named() {
        let mut s = Session::new();
        let r = run(&mut s, json!({"utility": "ENEL", "network": "aerial", "installed_kw": 12}));
        assert_eq!(r["candidates"], json!(["B2", "C1"]));
        assert_eq!(r["category"]["name"], "B2");
    }

    #[test]
    fn above_the_table_the_reply_says_where_it_ends() {
        let mut s = Session::new();
        let r = run(&mut s, json!({"utility": "ENEL", "network": "aerial_120_240", "installed_kw": 20}));
        assert_eq!(r["category"], Value::Null);
        assert!(r["category_note"].as_str().is_some_and(|n| n.contains("12")), "{r}");
        let r = run(&mut s, json!({"utility": "ENEL", "network": "aerial", "installed_kw": 80}));
        assert!(r["category_note"].as_str().is_some_and(|n| n.contains("75") && n.contains("primary")), "{r}");
    }

    #[test]
    fn hostile_or_misplaced_input_is_refused() {
        let mut s = Session::new();
        for p in [
            json!({"utility": "ENEL"}),
            json!({"utility": "ENEL", "network": "aerial"}),
            json!({"utility": "ENEL", "installed_kw": 5}),
            json!({"utility": "ENEL", "network": "sky", "installed_kw": 5}),
            json!({"utility": "ENEL", "network": "aerial", "installed_kw": -1}),
            json!({"utility": "ENEL", "network": "aerial", "installed_kw": 1e300}),
            json!({"utility": "ENEL", "network": "aerial", "installed_kw": "x"}),
            json!({"utility": "ENEL", "network": "aerial", "installed_kw": 5, "phases": 2.5}),
            json!({"utility": "ENEL", "network": "aerial", "installed_kw": 5, "phases": 4}),
            json!({"utility": "ENEL", "network": "aerial", "installed_kw": 5, "demand_kva": -2}),
            json!({"utility": "ENEL", "network": "aerial", "installed_kw": 5, "area": 40}),
            json!({"utility": "ENEL", "network": "aerial", "installed_kw": 5, "units": 1}),
            json!({"utility": "CPFL", "area": 40, "network": "aerial"}),
            json!({"utility": "CPFL", "area": 40, "installed_kw": 5}),
        ] {
            assert!(s.execute("demand", &p).is_err(), "{p}");
        }
    }
}

mod enel_more {
    use openarchistudio_core::engine::Session;
    use serde_json::Value;
    use serde_json::json;

    fn run(s: &mut Session, p: Value) -> Value {
        s.execute("demand", &p).unwrap_or_else(|e| panic!("demand {p}: {e}"))
    }

    #[test]
    fn the_other_networks_have_their_annexes() {
        let mut s = Session::new();
        let r = run(&mut s, json!({"utility": "ENEL", "network": "aerial_120_240", "installed_kw": 8}));
        assert_eq!((&r["annex"], &r["category"]["name"]), (&json!("C"), &json!("B1")));
        let r = run(&mut s, json!({"utility": "ENEL", "network": "underground_submersible", "installed_kw": 40}));
        assert_eq!((&r["annex"], &r["category"]["name"], &r["category"]["junction_box"]), (&json!("E"), &json!("C4"), &json!("type 3")));
        assert_eq!(r["category"]["available_kw"], Value::Null);
        let r = run(&mut s, json!({"utility": "ENEL", "network": "aerial_delta", "demand_current_a": 70, "phases": 3}));
        assert_eq!(r["annex"], "B");
        assert_eq!(r["category"]["names"], json!(["C5"]));
        assert_eq!(r["category"]["breaker_a"], 80.0);
        assert_eq!(r["category"]["entry_mm2"], 25.0);
        assert_eq!(r["installed_kw"], Value::Null);
    }

    #[test]
    fn the_delta_network_goes_by_current_and_the_others_by_load() {
        let mut s = Session::new();
        for p in [
            json!({"utility": "ENEL", "network": "aerial_delta", "installed_kw": 10}),
            json!({"utility": "ENEL", "network": "aerial_delta"}),
            json!({"utility": "ENEL", "network": "aerial_delta", "demand_current_a": -1}),
            json!({"utility": "ENEL", "network": "aerial_delta", "demand_current_a": 1e300}),
            json!({"utility": "ENEL", "network": "aerial", "installed_kw": 10, "demand_current_a": 40}),
        ] {
            assert!(s.execute("demand", &p).is_err(), "{p}");
        }
        let r = run(&mut s, json!({"utility": "ENEL", "network": "aerial_delta", "demand_current_a": 400}));
        assert_eq!(r["category"], Value::Null);
        assert!(r["category_note"].as_str().is_some_and(|n| n.contains("300")), "{r}");
    }
}

mod celesc_command {
    use openarchistudio_core::engine::Session;
    use serde_json::Value;
    use serde_json::json;

    fn run(s: &mut Session, p: Value) -> Value {
        s.execute("demand", &p).unwrap_or_else(|e| panic!("demand {p}: {e}"))
    }

    /// An apartment whose electrical design installs 22.4 kW, two-phase at 220/380 V, and works out a demand of 19.24 kVA: by its
    /// installed load Tabela 01 makes it B2, a 63 A breaker, whatever the demand the design took.
    #[test]
    fn an_apartment_is_framed_by_its_installed_load_and_its_demand_is_carried() {
        let mut s = Session::new();
        let r = run(&mut s, json!({"utility": "CELESC", "installed_kw": 22.426, "demand_kva": 19.24}));
        assert_eq!(r["table"], "01");
        assert_eq!(r["network"], "220/380");
        assert_eq!(r["category"]["name"], "B2");
        assert_eq!(r["category"]["breaker_a"], 63.0);
        assert_eq!((&r["category"]["phases"], &r["category"]["wires"]), (&json!(2), &json!(3)));
        assert_eq!(r["category"]["connection_mm2"], json!({"copper": 10.0, "aluminium": 10.0}));
        assert_eq!(r["demand_kva"], 19.24);
        assert!(r["source"].as_str().is_some_and(|t| t.contains("N-321.0001")), "{r}");
        assert!(r["demand_note"].as_str().is_some_and(|t| t.contains("designer")), "{r}");
    }

    #[test]
    fn a_three_phase_unit_says_the_demand_printed_beside_it() {
        let mut s = Session::new();
        let r = run(&mut s, json!({"utility": "CELESC", "installed_kw": 45, "demand_kva": 47}));
        assert_eq!(r["category"]["name"], "C3");
        assert_eq!(r["category"]["demand_kva"], json!({"over": 40.0, "up_to": 45.0}));
        assert!(r["category_note"].as_str().is_some_and(|n| n.contains("47")), "{r}");
        let r = run(&mut s, json!({"utility": "CELESC", "installed_kw": 70}));
        assert!(r["category_note"].as_str().is_some_and(|n| n.contains("note 1")), "{r}");
        let r = run(&mut s, json!({"utility": "CELESC", "installed_kw": 90}));
        assert_eq!(r["category"], Value::Null);
        assert!(r["category_note"].as_str().is_some_and(|n| n.contains("5.2.2.8")), "{r}");
    }

    #[test]
    fn what_celesc_does_not_take_is_refused() {
        let mut s = Session::new();
        for p in [
            json!({"utility": "CELESC"}),
            json!({"utility": "CELESC", "installed_kw": -1}),
            json!({"utility": "CELESC", "installed_kw": 1e300}),
            json!({"utility": "CELESC", "installed_kw": 5, "network": "127/220"}),
            json!({"utility": "CELESC", "installed_kw": 5, "network": "220/440", "phases": 3}),
            json!({"utility": "CELESC", "installed_kw": 5, "phases": 4}),
            json!({"utility": "CELESC", "installed_kw": 5, "area": 40}),
            json!({"utility": "CELESC", "installed_kw": 5, "demand_current_a": 40}),
        ] {
            assert!(s.execute("demand", &p).is_err(), "{p}");
        }
    }
}

mod project_s_utility {
    use openarchistudio_core::engine::Session;
    use serde_json::Value;
    use serde_json::json;

    fn run(s: &mut Session, id: &str, p: Value) -> Value {
        s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
    }

    /// CPFL's unit demand with its first category's A1 breaker changed to `a`.
    fn cpfl_with_a1(a: u32) -> Value {
        let c = openarchistudio_core::codes::find(openarchistudio_core::codes::Discipline::Electrical, "cpfl").unwrap();
        let mut u = c.sections["unit_demand"].clone();
        let rows = u["method"]["terms"]["categories"][0]["rows"].as_array_mut().unwrap();
        let a1 = rows.iter_mut().find(|r| r["name"] == "A1").unwrap();
        a1["breaker"] = json!(a);
        u
    }

    fn breaker(s: &mut Session, utility: &str) -> Value {
        let r = run(s, "demand", json!({"utility": utility, "area": 40}));
        r["category"]["breaker_a"].clone()
    }

    #[test]
    fn an_amendment_s_change_reaches_its_utility_wherever_it_stands_and_no_other() {
        let mut s = Session::new();
        let library = breaker(&mut s, "CPFL");
        run(&mut s, "building_code", json!({"discipline": "electrical", "set": "nbr-5410", "amendments": ["cpfl", "enel"]}));
        run(&mut s, "building_code", json!({"discipline": "electrical", "amend": "cpfl", "rules": {"unit_demand": cpfl_with_a1(40)}}));
        assert_eq!(breaker(&mut s, "CPFL"), json!(40.0), "CPFL's amendment holds 40 A though Enel stands over it");
        run(&mut s, "building_code", json!({"discipline": "electrical", "amendments": ["enel", "cpfl"]}));
        assert_eq!(breaker(&mut s, "CPFL"), json!(40.0), "in either order");
        run(&mut s, "building_code", json!({"discipline": "electrical", "amendments": ["enel"]}));
        assert_eq!(breaker(&mut s, "CPFL"), library, "CPFL no longer chosen: the library's");
    }

    #[test]
    fn a_project_held_to_a_utility_s_code_has_demand_take_that_utility_when_none_is_named() {
        let mut s = Session::new();
        assert!(s.execute("demand", &json!({"area": 40})).is_err(), "the project holds no utility's code, and none is named");
        for (code, utility, unit) in [("cpfl", "CPFL", json!({"area": 40})), ("hidropan", "HIDROPAN", json!({"installed_kw": 10}))] {
            run(&mut s, "building_code", json!({"discipline": "electrical", "set": "nbr-5410", "amendments": [code]}));
            let held = run(&mut s, "demand", unit.clone());
            assert_eq!(held["utility"], utility);
            let mut named = unit;
            named["utility"] = json!(utility);
            assert_eq!(held, run(&mut s, "demand", named), "the same as naming it");
        }
    }

    #[test]
    fn a_utility_s_tables_are_never_another_s() {
        let mut s = Session::new();
        let library = run(&mut s, "demand", json!({"utility": "CPFL", "area": 40}));
        run(&mut s, "building_code", json!({"discipline": "electrical", "set": "nbr-5410", "amendments": ["cpfl"]}));
        // Taking CPFL's method out of its amendment leaves CPFL's own, never Celesc's.
        let _ =
            s.execute("building_code", &json!({"discipline": "electrical", "amend": "cpfl", "rules": {"unit_demand": {"method": null}}}));
        let r = run(&mut s, "demand", json!({"utility": "CPFL", "area": 40}));
        assert_eq!(r["category"], library["category"], "{r}");
        assert!(!r.to_string().contains("N-321"), "no Celesc source: {r}");
    }

    #[test]
    fn a_change_to_a_utility_s_tables_is_made_in_its_amendment() {
        let mut s = Session::new();
        run(&mut s, "building_code", json!({"discipline": "electrical", "set": "nbr-5410", "amendments": ["cpfl"]}));
        // The project's own change has no utility it belongs to once another is chosen: it is refused, and says how.
        let e = s.execute("building_code", &json!({"discipline": "electrical", "rules": {"unit_demand": cpfl_with_a1(40)}})).unwrap_err();
        assert!(e.contains("amend"), "{e}");
        run(&mut s, "building_code", json!({"discipline": "electrical", "amendments": ["enel"]}));
        let r = run(&mut s, "demand", json!({"utility": "ENEL", "network": "aerial", "installed_kw": 10}));
        assert!(r.get("category").is_some() || r.get("annex").is_some(), "{r}");
    }
}
