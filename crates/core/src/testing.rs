//! What the tests in the core share with those in `crates/core-tests`: a house, random edits of a model, an
//! electrical board.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

/// Commands run, and a house to run them on.
pub mod house {
    use crate::engine::Session;
    use serde_json::Value;
    use serde_json::json;

    pub fn run(s: &mut Session, id: &str, p: Value) -> Value {
        s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
    }

    /// An 8 x 6 m box of walls on Level 1 (ids 3 to 6, the bottom one first).
    pub fn house(s: &mut Session) -> Vec<u64> {
        let r = run(s, "wall", json!({"points": [[0, 0], [8000, 0], [8000, 6000], [0, 6000]], "closed": true}));
        r["ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect()
    }
}

/// Random edits of a small tower, valid and not, from a seed, so a failure can be run again.
pub mod random {
    use crate::engine::Session;
    use crate::model::Element;
    use crate::model::Id;
    use serde_json::Value;
    use serde_json::json;

    /// xorshift64*: enough to pick edits, the same every run.
    pub struct Dice(pub u64);

    impl Dice {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }

        pub fn below(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }

        pub fn mm(&mut self, span: i64) -> i64 {
            (self.next() % (2 * span as u64 + 1)) as i64 - span
        }
    }

    /// An element of one of `categories`, picked by the dice.
    pub fn pick(s: &Session, dice: &mut Dice, categories: &[&str]) -> Option<Id> {
        let ids: Vec<Id> = s.model.elements.iter().filter(|(_, e)| categories.contains(&e.category())).map(|(id, _)| *id).collect();
        ids.get(dice.below(ids.len())).copied()
    }

    /// Frames the walls of the tower's type with a structure layer (`framing.rs`), its first slab on joists over a beam
    /// (`framing/floor.rs`) and a gable roof beside it on rafters over another (`framing/roof.rs`), so random edits move, copy and
    /// delete framed walls, the windows in them, the walls standing on the floor, the beams under it and the roof: their members
    /// are worked out from them, and every cache must follow.
    pub fn frame_some(s: &mut Session) {
        let walls: Vec<Id> = s
            .model
            .elements
            .iter()
            .filter(|(_, e)| matches!(e, Element::Wall(w) if w.type_name == "Exterior - 300mm"))
            .map(|(id, _)| *id)
            .collect();
        assert!(!walls.is_empty(), "the tower has walls to frame");
        s.execute("frame", &json!({"ids": walls})).unwrap_or_else(|e| panic!("{e}"));
        let floor = s.model.elements.iter().find(|(_, e)| matches!(e, Element::Floor(_))).map(|(id, _)| *id).expect("the tower has a slab");
        let joists = json!({"category": "floor", "name": "Joists 184", "layers": [{"function": "structure", "material": "Timber", "thickness": 184}]});
        for (cmd, p) in [
            ("type", joists),
            ("modify", json!({"id": floor, "type": "Joists 184"})),
            ("beam", json!({"points": [[0, 15_000], [36_000, 15_000]], "offset": -184})),
            ("frame", json!({"id": floor, "angle": 90})),
        ] {
            s.execute(cmd, &p).unwrap_or_else(|e| panic!("{cmd} {p}: {e}"));
        }
        // A gable roof beside it on rafters over a beam under its south slope (`framing/roof.rs`).
        let level = s.model.levels().first().map(|(id, _)| *id).expect("the tower has a level");
        let rafters = json!({"category": "roof", "name": "Rafters 235", "layers": [{"function": "structure", "material": "Timber", "thickness": 235}]});
        s.execute("type", &rafters).unwrap_or_else(|e| panic!("{e}"));
        let roof = s
            .execute(
                "roof",
                &json!({"boundary": [[40_000, 0], [48_000, 0], [48_000, 6000], [40_000, 6000]], "gables": [1, 3], "slope": 30,
                        "type": "Rafters 235", "level": level, "offset": 3000, "overhang": 0}),
            )
            .unwrap_or_else(|e| panic!("{e}"))["id"]
            .clone();
        let top = 3000.0 + 1500.0 * 30f64.to_radians().tan();
        for (cmd, p) in
            [("beam", json!({"points": [[40_000, 1500], [48_000, 1500]], "level": level, "offset": top})), ("frame", json!({"id": roof}))]
        {
            s.execute(cmd, &p).unwrap_or_else(|e| panic!("{cmd} {p}: {e}"));
        }
    }

    pub fn edit(s: &mut Session, dice: &mut Dice) -> (String, Value) {
        let any = ["wall", "door", "window", "component", "structuralcolumn", "beam", "pipe", "conduit", "room", "ceiling", "tag"];
        let by = |dice: &mut Dice| json!([dice.mm(3000), dice.mm(3000)]);
        match dice.below(9) {
            0 | 1 => ("move".into(), json!({"ids": [pick(s, dice, &any)], "by": by(dice)})),
            2 => ("copy".into(), json!({"ids": [pick(s, dice, &any)], "by": by(dice)})),
            3 => ("delete".into(), json!({"ids": [pick(s, dice, &any)]})),
            4 => {
                let (x, y) = (dice.mm(18_000) + 18_000, dice.mm(18_000) + 18_000);
                ("wall".into(), json!({"points": [[x, y], [x + dice.mm(6000), y + dice.mm(6000)]], "height": 4000}))
            }
            5 => ("door".into(), json!({"at": [dice.mm(18_000) + 18_000, dice.mm(18_000) + 18_000]})),
            6 => (
                "rotate".into(),
                json!({"ids": [pick(s, dice, &["component", "structuralcolumn"])], "about": [18_000, 18_000], "angle": dice.mm(180)}),
            ),
            7 => {
                let wall = pick(s, dice, &["wall"]);
                ("move".into(), json!({"ids": [wall], "by": by(dice), "end": if dice.below(2) == 0 { "start" } else { "end" }}))
            }
            _ => ("room".into(), json!({"point": [dice.mm(18_000) + 18_000, dice.mm(18_000) + 18_000]})),
        }
    }

    /// An edit of the kinds the other mixes leave out: 3D dimensions and camera views, how a 3D view draws and
    /// what it sketches on, a wall's top offset, a room's colour, a floor's shape points, split lines and falls, a roof with a
    /// slope for each edge, a schedule of several categories, a length typed into a dimension and a segment locked, bars a beam is
    /// reinforced with, plan symbols and a component of them, a spot slope, the project's voltages; then moved, copied, deleted,
    /// undone and redone.
    pub fn edit_more(s: &mut Session, dice: &mut Dice) -> (String, Value) {
        let at = |dice: &mut Dice| [dice.mm(15_000) + 18_000, dice.mm(15_000) + 18_000];
        let level = |s: &Session, dice: &mut Dice| {
            let levels = s.model.levels();
            levels.get(dice.below(levels.len())).map(|(id, _)| *id)
        };
        let new = ["dimension3d", "view3d", "roof", "rebar", "spot", "component", "schedule"];
        match dice.below(24) {
            0 => {
                let ([x, y], z) = (at(dice), dice.mm(2000) + 2000);
                let to = [x + dice.mm(6000), y, z];
                ("dimension_3d".into(), json!({"refs": [{"at": [x, y, z]}, {"at": to}], "at": [x, y - 1000 - dice.mm(500), z]}))
            }
            1 => {
                let [x, y] = at(dice);
                let p = json!({"eye": [x - 20_000, y - 20_000, 1700 + dice.mm(1000)], "target": [x, y, 1500]});
                ("camera".into(), p)
            }
            // A camera view's eye and target written back, as the 3D view does once the hand lets it be.
            2 => match pick(s, dice, &["view3d"]) {
                Some(v) => {
                    let [x, y] = at(dice);
                    ("camera".into(), json!({"view": v, "eye": [x - 15_000, y + 15_000, 3000], "target": [x, y, dice.mm(1000) + 1000]}))
                }
                None => ("camera".into(), json!({"eye": [-10_000, -10_000, 2000], "target": [18_000, 18_000, 0]})),
            },
            3 => (
                "graphic_display_options".into(),
                json!({"edges": dice.below(2) == 0, "silhouette": dice.below(5), "ambient_shadows": dice.below(2) == 0}),
            ),
            4 => ("work_plane".into(), json!({"level": level(s, dice), "offset": dice.mm(1000)})),
            5 => {
                let wall = pick(s, dice, &["wall"]);
                ("modify".into(), json!({"ids": [wall], "top_level": level(s, dice), "top_offset": dice.mm(1500)}))
            }
            6 => (
                "type".into(),
                json!({"category": "room", "name": "Standard", "colour": [dice.below(256), dice.below(256), dice.below(256)]}),
            ),
            7 => ("add_point".into(), json!({"id": pick(s, dice, &["floor", "roof"]), "at": at(dice), "offset": dice.mm(80)})),
            8 => {
                let a = at(dice);
                ("add_split_line".into(), json!({"id": pick(s, dice, &["floor", "roof"]), "a": a, "b": [a[0] + dice.mm(9000), a[1]]}))
            }
            9 => ("falls".into(), json!({"id": pick(s, dice, &["floor", "roof"]), "drains": [at(dice)], "fall": 1.5})),
            10 => ("reset_shape".into(), json!({"id": pick(s, dice, &["floor", "roof"])})),
            11 => {
                let [x, y] = at(dice);
                let (w, d) = (6000 + dice.below(6000) as i64, 6000 + dice.below(6000) as i64);
                let slopes: Vec<usize> = (0..4).map(|_| dice.below(4) * 10).collect();
                ("roof".into(), json!({"boundary": [[x, y], [x + w, y], [x + w, y + d], [x, y + d]], "slope": 0, "slopes": slopes}))
            }
            12 => {
                let roof = pick(s, dice, &["roof"]);
                ("modify".into(), json!({"ids": [roof], "slopes": [dice.below(3) * 15, 0, dice.below(3) * 15, 0]}))
            }
            13 => {
                let n = dice.below(1000);
                let categories = json!(["walls", "doors", "rooms"]);
                ("schedule".into(), json!({"name": format!("Mixed {n}"), "category": "multicategory", "categories": categories}))
            }
            // A length typed into a dimension (an office is 3000 wide, and less leaves its windows no room); or, now and then, one
            // across an office, from wall to wall.
            14 => match pick(s, dice, &["dimension"]) {
                Some(d) if dice.below(3) > 0 => ("dimension_value".into(), json!({"id": d, "value": 3000 + dice.below(3000)})),
                _ => {
                    let k = dice.below(10) as i64;
                    ("dimension".into(), json!({"refs": [[3000 * k, 2000], [3000 * k + 3000, 2000]], "at": [3000 * k + 1500, 1500]}))
                }
            },
            15 => ("dimension_constraint".into(), json!({"id": pick(s, dice, &["dimension"]), "locked": [0]})),
            16 => {
                let bars = json!({"cover": 25, "bottom": {"count": 2 + dice.below(3), "diameter": 16}, "stirrup": {"diameter": 5, "spacing": 150}});
                let mut p = json!({"host": pick(s, dice, &["beam"])});
                if let (Some(p), Some(bars)) = (p.as_object_mut(), bars.as_object()) {
                    p.extend(bars.clone());
                }
                ("reinforce".into(), p)
            }
            17 => ("symbol_set".into(), json!({"set": "arei"})),
            18 => {
                let symbols: Vec<String> =
                    s.model.objects.iter().filter(|(_, f)| f.forms.is_empty() && !f.symbols.is_empty()).map(|(n, _)| n.clone()).collect();
                match symbols.get(dice.below(symbols.len())) {
                    Some(object) => ("component".into(), json!({"object": object, "at": at(dice), "level": level(s, dice)})),
                    None => ("symbol_set".into(), json!({"set": "arei"})),
                }
            }
            19 => ("spot_slope".into(), json!({"at": at(dice)})),
            20 => ("voltage".into(), json!({"name": format!("{} V", 100 + dice.below(300)), "nominal": 100 + dice.below(300)})),
            21 => {
                let by = json!([dice.mm(3000), dice.mm(3000)]);
                if dice.below(2) == 0 {
                    ("move".into(), json!({"ids": [pick(s, dice, &new)], "by": by}))
                } else {
                    ("copy".into(), json!({"ids": [pick(s, dice, &new)], "by": by}))
                }
            }
            22 => ("delete".into(), json!({"ids": [pick(s, dice, &new)]})),
            _ => (if dice.below(2) == 0 { "undo" } else { "redo" }.into(), json!({})),
        }
    }
}

/// An electrical board, its lamps and circuits, through the commands.
pub mod circuits {
    use crate::engine::Session;
    use crate::model::Element;
    use crate::model::Id;
    use serde_json::Value;
    use serde_json::json;

    pub fn run(s: &mut Session, id: &str, p: Value) -> Value {
        s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
    }

    pub fn fails(s: &mut Session, id: &str, p: Value) -> String {
        let before = s.model.clone();
        let e = s.execute(id, &p).expect_err(&format!("{id} {p} should fail"));
        assert_eq!(*s.model, *before, "a refused {id} changes nothing");
        e
    }

    pub fn place(s: &mut Session, object: &str, at: [i32; 2]) -> Id {
        run(s, "component", json!({"object": object, "at": at}))["id"].as_u64().unwrap()
    }

    /// A distribution board on `system` (127/220 V unless said), taking 24 single-pole breakers and 63 A.
    pub fn board_on(s: &mut Session, system: &str) -> Id {
        let b = place(s, "Distribution Board", [0, 0]);
        run(s, "panel", json!({"id": b, "distribution": system, "mains": 63, "slots": 24}));
        b
    }

    pub fn board(s: &mut Session) -> Id {
        board_on(s, "127/220 V")
    }

    /// Ceiling luminaires of 12 VA each (127 V, one pole), placed in a row.
    pub fn lamps(s: &mut Session, n: i32) -> Vec<Id> {
        (0..n).map(|i| place(s, "Ceiling Luminaire", [1000 + 1000 * i, 1000])).collect()
    }

    pub fn circuits(s: &Session) -> Vec<Id> {
        s.model.elements.iter().filter(|(_, e)| matches!(e, Element::Circuit(_))).map(|(id, _)| *id).collect()
    }

    pub fn make(s: &mut Session, p: Value) -> Id {
        run(s, "circuit", p)["id"].as_u64().unwrap()
    }
}
