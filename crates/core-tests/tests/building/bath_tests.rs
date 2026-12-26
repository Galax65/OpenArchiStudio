//! The volumes of NBR 5410:2004 item 9.1 around a tub and a shower, and what may stand in each, worked by hand.

mod command {
    use openarchistudio_core::engine::Session;
    use serde_json::Value;
    use serde_json::json;

    fn run(s: &mut Session, p: Value) -> Value {
        s.execute("bath_volumes", &p).unwrap_or_else(|e| panic!("bath_volumes {p}: {e}"))
    }

    #[test]
    fn things_come_back_with_their_volume_and_verdict() {
        let mut s = Session::new();
        let r = run(
            &mut s,
            json!({"fixture": {"outline": [[0, 0], [900, 0], [900, 900], [0, 900]]},
            "things": [
              {"name": "TUG lavatory", "kind": "outlet", "at": [450, 1700, 1100], "ip": 1, "rcd": 30},
              {"name": "Switch", "kind": "switch", "at": [450, 1200, 1100], "ip": 1},
              {"name": "Ceiling light", "kind": "luminaire", "at": [450, 450, 2500], "ip": 4, "class": "II"},
              {"name": "Hall outlet", "kind": "outlet", "at": [450, 5000, 300]}
            ]}),
        );
        let t = &r["things"];
        assert_eq!((&t[0]["volume"], &t[0]["ok"]), (&json!("3"), &json!(true)), "{r}");
        assert_eq!((&t[1]["volume"], &t[1]["ok"]), (&json!("2"), &json!(false)), "{r}");
        assert_eq!((&t[2]["volume"], &t[2]["ok"]), (&json!("2"), &json!(true)), "{r}");
        assert_eq!((&t[3]["volume"], &t[3]["ok"]), (&json!(null), &json!(true)), "{r}");
        assert_eq!(r["failing"], json!(["Switch"]));
        assert_eq!(r["standard"], "NBR 5410:2004");
        assert!(r["standard_source"].as_str().is_some_and(|x| x.contains("9.1") && x.contains("IEC 60364-7-701")), "{r}");
        assert!(t[1]["sources"].as_array().is_some_and(|a| !a.is_empty()), "{r}");
        assert!(r["not_covered"].as_str().is_some_and(|n| n.contains("partitions")), "{r}");
        assert_eq!(openarchistudio_core::engine::find("bath_volumes").map(|c| c.undoable), Some(false));
    }

    #[test]
    fn a_shower_and_a_public_bathroom() {
        let mut s = Session::new();
        let r = run(
            &mut s,
            json!({"fixture": {"shower": [0, 0], "floor": 0}, "public": true,
                   "things": [{"name": "L", "kind": "luminaire", "at": [1000, 0, 2600], "ip": 4, "class": "II"}]}),
        );
        assert_eq!(r["things"][0]["volume"], "2");
        assert_eq!(r["things"][0]["ip_min"], 5);
        assert_eq!(r["things"][0]["ok"], false);
    }

    #[test]
    fn hostile_input_is_refused() {
        let mut s = Session::new();
        let fx = json!({"shower": [0, 0]});
        let ok = json!({"kind": "switch", "at": [0, 0, 0]});
        for p in [
            json!([]),
            json!({}),
            json!({"fixture": fx.clone()}),
            json!({"fixture": fx.clone(), "things": []}),
            json!({"fixture": {}, "things": [ok.clone()]}),
            json!({"fixture": {"shower": [0, 0], "outline": [[0, 0], [1, 0], [1, 1]]}, "things": [ok.clone()]}),
            json!({"fixture": {"outline": [[0, 0], [1, 0]]}, "things": [ok.clone()]}),
            json!({"fixture": {"shower": [1e300, 0]}, "things": [ok.clone()]}),
            json!({"fixture": {"shower": [0, 0], "rim": -1}, "things": [ok.clone()]}),
            json!({"fixture": {"shower": [0, 0], "colour": 1}, "things": [ok.clone()]}),
            json!({"fixture": fx.clone(), "things": [5]}),
            json!({"fixture": fx.clone(), "things": [{"kind": "toaster", "at": [0, 0, 0]}]}),
            json!({"fixture": fx.clone(), "things": [{"kind": "switch"}]}),
            json!({"fixture": fx.clone(), "things": [{"kind": "switch", "at": [0, 0]}]}),
            json!({"fixture": fx.clone(), "things": [{"kind": "switch", "at": [0, 0, 0], "ip": 9}]}),
            json!({"fixture": fx.clone(), "things": [{"kind": "switch", "at": [0, 0, 0], "class": "IV"}]}),
            json!({"fixture": fx.clone(), "things": [{"kind": "switch", "at": [0, 0, 0], "supply": "battery"}]}),
            json!({"fixture": fx.clone(), "things": [{"kind": "switch", "at": [0, 0, 0], "rcd": -1}]}),
            json!({"fixture": fx.clone(), "things": [{"kind": "switch", "at": [0, 0, 0], "voltage": "x"}]}),
            json!({"fixture": fx.clone(), "things": [{"kind": "switch", "at": [0, 0, 0], "colour": 1}]}),
            json!({"fixture": fx.clone(), "things": [ok.clone()], "public": "yes"}),
            json!({"fixture": fx.clone(), "things": [ok.clone()], "standard": "BS 7671"}),
            json!({"fixture": fx.clone(), "things": [ok.clone()], "units": 1}),
        ] {
            assert!(s.execute("bath_volumes", &p).is_err(), "{p}");
        }
    }
}
