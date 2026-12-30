//! BIMCraft reads both imported DXF and the DXF stream produced by our DWG reader.
//! Keep the drawing and color types unchanged through the import boundary.

use crate::geom::P2;
pub use bimcraft_core::dxf::*;

/// Apply the decoder's limit to metadata before allocating a buffer for the drawing.
pub fn too_big(len: u64) -> Option<String> {
    (len > MAX_BYTES as u64).then(|| format!("is too large ({len} bytes; up to {MAX_BYTES})"))
}

// Match the DXF reader when assembling an editable polyline from a circular CAD entity.
const CURVE_STEPS: usize = 64;

/// Points along the arc from `start` through `sweep` degrees (counter-clockwise when positive), both ends included.
pub fn arc_points(c: P2, r: f64, start: f64, sweep: f64) -> Vec<P2> {
    let n = ((sweep.abs() / 360.0 * CURVE_STEPS as f64).ceil() as usize).clamp(2, CURVE_STEPS);
    (0..=n)
        .map(|i| {
            let a = (start + sweep * i as f64 / n as f64).to_radians();
            c + P2(a.cos(), a.sin()) * r
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Rgb;

    fn arc(r: f64, start: f64, end: f64) -> Shape {
        let entity = format!("0\nARC\n10\n0\n20\n0\n40\n{r}\n50\n{start}\n51\n{end}\n");
        drawing(&entity).entities.remove(0).shape
    }

    #[test]
    fn an_arcs_box_is_round_its_sweep_not_its_circle() {
        let near = |a: [P2; 2], b: [P2; 2]| a.iter().zip(&b).all(|(p, q)| p.dist(*q) < 1e-6);
        // A quarter from east to north.
        let quarter = arc(10.0, 0.0, 90.0);
        assert!(near(quarter.bounds(), [P2(0.0, 0.0), P2(10.0, 10.0)]), "{:?}", quarter.bounds());
        // From north-east to south-east the long way: through north, west and south.
        let most = arc(10.0, 45.0, 315.0);
        assert!(near(most.bounds(), [P2(-10.0, -10.0), P2(45f64.to_radians().cos() * 10.0, 10.0)]), "{:?}", most.bounds());
        // Across east, from 350 to 10 degrees: a sliver of a great circle, as a near-straight wall is drawn.
        let sliver = arc(30_000.0, 359.0, 1.0);
        let [lo, hi] = sliver.bounds();
        assert!(hi.0 - lo.0 < 10.0 && hi.1 - lo.1 < 1100.0 && (hi.0 - 30_000.0).abs() < 1e-6, "{lo:?} {hi:?}");
    }

    /// Pairs as a file writes them: a code line, then its value.
    fn pairs(list: &[(i32, &str)]) -> String {
        list.iter().map(|(c, v)| format!("{c}\n{v}\n")).collect()
    }

    /// A file of these sections; an empty one is left out.
    fn file(header: &str, tables: &str, blocks: &str, entities: &str) -> String {
        let mut s = String::new();
        for (name, body) in [("HEADER", header), ("TABLES", tables), ("BLOCKS", blocks)] {
            if !body.is_empty() {
                s += &format!("0\nSECTION\n2\n{name}\n{body}0\nENDSEC\n");
            }
        }
        format!("{s}0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n")
    }

    fn drawing(entities: &str) -> Dxf {
        read_text(&file("", "", "", entities)).unwrap()
    }

    fn near(a: P2, b: P2) -> bool {
        a.dist(b) < 1e-6
    }

    fn has_point_near(pts: &[P2], p: P2) -> bool {
        pts.iter().any(|q| q.dist(p) < 1e-6)
    }

    fn shapes(d: &Dxf) -> Vec<&Shape> {
        d.entities.iter().map(|e| &e.shape).collect()
    }

    #[test]
    fn an_lwpolylines_elevation_is_kept_for_all_its_points() {
        // 38 = 2881.5, two vertices, one bulge: the arc's points all share it.
        let d = drawing(&pairs(&[
            (0, "LWPOLYLINE"),
            (90, "2"),
            (70, "0"),
            (38, "2881.5"),
            (10, "0"),
            (20, "0"),
            (42, "1"),
            (10, "100"),
            (20, "0"),
        ]));
        assert_eq!(d.entities[0].z, Some(Z::Flat(2881.5)));
        let Shape::Polyline { pts, .. } = &d.entities[0].shape else { panic!("{:?}", d.entities[0]) };
        assert!(pts.len() > 10, "{pts:?}");
        assert_eq!(d.entities[0].z_at(pts.len() - 1), Some(2881.5));
        assert_eq!(d.entities[0].z.as_ref().and_then(Z::range), Some((2881.5, 2881.5)));
    }

    #[test]
    fn a_line_keeps_both_ends_elevations_and_a_point_its_own() {
        let d = drawing(&pairs(&[
            (0, "LINE"),
            (10, "0"),
            (20, "0"),
            (30, "10"),
            (11, "5"),
            (21, "0"),
            (31, "12"),
            (0, "LINE"),
            (10, "0"),
            (20, "0"),
            (30, "7"),
            (11, "5"),
            (21, "0"),
            (31, "7"),
            (0, "POINT"),
            (10, "9"),
            (20, "9"),
            (30, "-3.25"),
        ]));
        assert_eq!(d.entities[0].z, Some(Z::Each(vec![10.0, 12.0])));
        assert_eq!(d.entities[0].z_at(1), Some(12.0));
        assert_eq!(d.entities[0].z.as_ref().and_then(Z::range), Some((10.0, 12.0)));
        // Equal ends are one elevation.
        assert_eq!(d.entities[1].z, Some(Z::Flat(7.0)));
        assert_eq!(d.entities[2].z, Some(Z::Flat(-3.25)));
    }

    #[test]
    fn a_3d_polylines_vertices_keep_each_elevation() {
        // Flag 8: a 3D polyline. Its second vertex carries a bulge, which a 3D polyline ignores.
        let d = drawing(&pairs(&[
            (0, "POLYLINE"),
            (66, "1"),
            (70, "8"),
            (0, "VERTEX"),
            (10, "0"),
            (20, "0"),
            (30, "10"),
            (70, "32"),
            (0, "VERTEX"),
            (10, "5"),
            (20, "0"),
            (30, "11"),
            (42, "1"),
            (70, "32"),
            (0, "VERTEX"),
            (10, "5"),
            (20, "5"),
            (30, "12.5"),
            (70, "32"),
            (0, "SEQEND"),
        ]));
        assert_eq!(d.entities[0].shape, Shape::Polyline { pts: vec![P2(0.0, 0.0), P2(5.0, 0.0), P2(5.0, 5.0)], closed: false });
        assert_eq!(d.entities[0].z, Some(Z::Each(vec![10.0, 11.0, 12.5])));
    }

    #[test]
    fn a_2d_polylines_elevation_is_its_own_point_z() {
        let d = drawing(&pairs(&[
            (0, "POLYLINE"),
            (66, "1"),
            (70, "0"),
            (10, "0"),
            (20, "0"),
            (30, "2900"),
            (0, "VERTEX"),
            (10, "0"),
            (20, "0"),
            (0, "VERTEX"),
            (10, "5"),
            (20, "0"),
            (0, "SEQEND"),
        ]));
        assert_eq!(d.entities[0].z, Some(Z::Flat(2900.0)));
    }

    #[test]
    fn a_mirrored_ocs_negates_only_ocs_elevations() {
        // Extrusion (0, 0, -1): an LWPOLYLINE's 38 is measured along -z; a LINE is in world coordinates.
        let d = drawing(&pairs(&[
            (0, "LWPOLYLINE"),
            (90, "2"),
            (70, "0"),
            (38, "5"),
            (210, "0"),
            (220, "0"),
            (230, "-1"),
            (10, "0"),
            (20, "0"),
            (10, "1"),
            (20, "0"),
            (0, "LINE"),
            (10, "0"),
            (20, "0"),
            (30, "5"),
            (11, "1"),
            (21, "0"),
            (31, "5"),
            (210, "0"),
            (220, "0"),
            (230, "-1"),
        ]));
        assert_eq!(d.entities[0].z, Some(Z::Flat(-5.0)));
        assert_eq!(d.entities[1].z, Some(Z::Flat(5.0)));
    }

    #[test]
    fn a_blocks_elevations_go_through_its_inserts_z_and_z_scale() {
        // B holds a point at z 2; C places B at z 100, three times as tall; the drawing places C at z 10: 10 + 100 + 3 × 2.
        let blocks = pairs(&[
            (0, "BLOCK"),
            (8, "0"),
            (2, "B"),
            (70, "0"),
            (10, "0"),
            (20, "0"),
            (0, "POINT"),
            (8, "0"),
            (10, "1"),
            (20, "1"),
            (30, "2"),
            (0, "ENDBLK"),
            (0, "BLOCK"),
            (8, "0"),
            (2, "C"),
            (70, "0"),
            (10, "0"),
            (20, "0"),
            (0, "INSERT"),
            (8, "0"),
            (2, "B"),
            (10, "0"),
            (20, "0"),
            (30, "100"),
            (43, "3"),
            (0, "ENDBLK"),
        ]);
        let entities = pairs(&[(0, "INSERT"), (8, "0"), (2, "C"), (10, "0"), (20, "0"), (30, "10")]);
        let d = read_text(&file("", "", &blocks, &entities)).unwrap();
        assert_eq!(d.entities.len(), 1, "{d:?}");
        assert_eq!(d.entities[0].z, Some(Z::Flat(116.0)));
    }

    #[test]
    fn a_mirrored_insert_turns_its_blocks_elevations_over() {
        // An INSERT is in its own coordinate system: extruded down (230 -1), its z and its block's are along -z.
        let blocks = pairs(&[
            (0, "BLOCK"),
            (8, "0"),
            (2, "B"),
            (70, "0"),
            (10, "0"),
            (20, "0"),
            (0, "POINT"),
            (8, "0"),
            (10, "1"),
            (20, "1"),
            (30, "2"),
            (0, "ENDBLK"),
        ]);
        let entities = pairs(&[(0, "INSERT"), (8, "0"), (2, "B"), (10, "0"), (20, "0"), (30, "10"), (210, "0"), (220, "0"), (230, "-1")]);
        let d = read_text(&file("", "", &blocks, &entities)).unwrap();
        assert_eq!(d.entities[0].z, Some(Z::Flat(-12.0)), "{d:?}");
    }

    #[test]
    fn a_hostile_elevation_is_refused_or_left_out() {
        // An elevation no number a drawing holds (as a buggy exporter writes) loses the elevation, not the file: these drew
        // before elevations were read, and still do.
        let bad = pairs(&[
            (0, "POINT"),
            (10, "0"),
            (20, "0"),
            (30, "nan"),
            (0, "LWPOLYLINE"),
            (90, "2"),
            (38, "1e400"),
            (10, "0"),
            (20, "0"),
            (10, "1"),
            (20, "0"),
            (0, "LINE"),
            (10, "0"),
            (20, "0"),
            (30, "-1.#IND"),
            (11, "1"),
            (21, "0"),
            (31, "3"),
        ]);
        let d = read_text(&file("", "", "", &bad)).unwrap();
        assert_eq!(d.entities.len(), 3, "{d:?}");
        assert!(d.entities.iter().all(|e| e.z.is_none()), "{d:?}");
        assert_eq!(d.left_out.get("an elevation it can't read"), Some(&3), "{d:?}");
        // A plan point that isn't a number still refuses the file, as it did.
        assert!(read_text(&file("", "", "", &pairs(&[(0, "POINT"), (10, "nan"), (20, "0")]))).is_err());
        // Within the file's limit, scaled past it by an INSERT: left out, not kept.
        let blocks = pairs(&[
            (0, "BLOCK"),
            (8, "0"),
            (2, "B"),
            (70, "0"),
            (10, "0"),
            (20, "0"),
            (0, "POINT"),
            (8, "0"),
            (10, "0"),
            (20, "0"),
            (30, "1e11"),
            (0, "ENDBLK"),
        ]);
        let entities = pairs(&[(0, "INSERT"), (8, "0"), (2, "B"), (10, "0"), (20, "0"), (43, "1e6")]);
        let d = read_text(&file("", "", &blocks, &entities)).unwrap();
        assert!(d.entities.is_empty() && d.left_out.contains_key("past what a drawing holds"), "{d:?}");
    }

    #[test]
    fn an_entity_without_a_third_coordinate_has_no_elevation() {
        let d = drawing(&pairs(&[
            (0, "LWPOLYLINE"),
            (90, "2"),
            (70, "0"),
            (10, "0"),
            (20, "0"),
            (10, "1"),
            (20, "0"),
            (0, "LINE"),
            (10, "0"),
            (20, "0"),
            (11, "5"),
            (21, "0"),
            // Circles carry none in this slice, whatever their centre's z.
            (0, "CIRCLE"),
            (10, "0"),
            (20, "0"),
            (30, "4"),
            (40, "1"),
        ]));
        assert_eq!(d.entities.len(), 3);
        assert!(d.entities.iter().all(|e| e.z.is_none()), "{:?}", d.entities);
        assert_eq!(d.entities[0].z_at(0), None);
    }

    #[test]
    fn a_line_a_circle_and_an_arc_read_with_their_layer_colour_and_linetype() {
        let d = drawing(&pairs(&[
            (0, "LINE"),
            (8, "WALLS"),
            (62, "1"),
            (6, "HIDDEN"),
            (370, "35"),
            (10, "0"),
            (20, "0"),
            (30, "0"),
            (11, "4000"),
            (21, "0"),
            (31, "0"),
            (0, "CIRCLE"),
            (8, "COLS"),
            (420, "65280"),
            (10, "100"),
            (20, "200"),
            (40, "50"),
            (0, "ARC"),
            (10, "0"),
            (20, "0"),
            (40, "10"),
            (50, "90"),
            (51, "180"),
        ]));
        assert_eq!(d.entities.len(), 3, "{d:?}");
        let line = &d.entities[0];
        assert_eq!(
            (line.layer.as_str(), line.color, line.linetype.as_deref(), line.weight),
            ("WALLS", Color::Index(1), Some("HIDDEN"), Some(0.35))
        );
        assert_eq!(line.shape, Shape::Line(P2(0.0, 0.0), P2(4000.0, 0.0)));
        let circle = &d.entities[1];
        assert_eq!((circle.color, circle.linetype.as_deref(), circle.weight), (Color::True(0, 255, 0), None, None));
        assert_eq!(circle.shape, Shape::Circle { c: P2(100.0, 200.0), r: 50.0 });
        assert_eq!(d.entities[2].shape, Shape::Arc { c: P2(0.0, 0.0), r: 10.0, start: 90.0, end: 180.0 });
        assert_eq!(d.entities[2].layer, "0", "no layer named: layer 0");
        // A layer an entity names and no table does is a layer still, with defaults; and the drawing's bounds.
        let names: Vec<&str> = d.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["WALLS", "COLS", "0"]);
        assert_eq!(d.layer("COLS").map(|l| (l.color, l.off, l.frozen)), Some((Color::Index(7), false, false)));
        assert_eq!(d.bounds(), Some([P2(-10.0, 0.0), P2(4000.0, 250.0)]), "the arc from north to west, not its circle");
        assert!(d.left_out.is_empty(), "{:?}", d.left_out);
        assert_eq!((d.scale, d.unit.as_str()), (None, "unitless"));
    }

    #[test]
    fn the_header_says_the_unit_the_version_and_the_extents() {
        let header = |units: &str| {
            pairs(&[
                (9, "$ACADVER"),
                (1, "AC1027"),
                (9, "$INSUNITS"),
                (70, units),
                (9, "$LTSCALE"),
                (40, "2"),
                (9, "$EXTMIN"),
                (10, "-1"),
                (20, "-2"),
                (30, "0"),
                (9, "$EXTMAX"),
                (10, "10"),
                (20, "5"),
                (30, "0"),
            ])
        };
        let d = read_text(&file(&header("6"), "", "", &pairs(&[(0, "POINT"), (10, "1"), (20, "1")]))).unwrap();
        assert_eq!((d.scale, d.unit.as_str(), d.version.as_str(), d.ltscale), (Some(1000.0), "m", "AC1027", 2.0));
        assert_eq!(d.extents, Some([P2(-1.0, -2.0), P2(10.0, 5.0)]));
        for (code, scale, unit) in [
            ("1", Some(25.4), "in"),
            ("2", Some(304.8), "ft"),
            ("4", Some(1.0), "mm"),
            ("5", Some(10.0), "cm"),
            ("0", None, "unitless"),
            ("19", None, "light years"),
        ] {
            let d = read_text(&file(&header(code), "", "", &pairs(&[(0, "POINT"), (10, "1"), (20, "1")]))).unwrap();
            assert_eq!((d.scale, d.unit.as_str()), (scale, unit), "$INSUNITS {code}");
        }
        // Extents the wrong way round are none.
        let bad = header("4").replace("10\n10\n20\n5\n", "10\n-10\n20\n5\n");
        assert_eq!(read_text(&file(&bad, "", "", &pairs(&[(0, "POINT"), (10, "1"), (20, "1")]))).unwrap().extents, None);
    }

    #[test]
    fn a_layers_name_written_with_unicode_escapes_reads_whole() {
        // As a DXF 2004 whose header names a code page writes what isn't in it; an escape that isn't one stays as written.
        let text = "0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n0\nLAYER\n2\nMOBILI\\U+00C1RIO\n70\n0\n62\n7\n0\nLAYER\n2\nA\\U+ZZ\n70\n0\n62\n7\n0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nLINE\n8\nMOBILI\\U+00C1RIO\n10\n0\n20\n0\n11\n10\n21\n0\n0\nLINE\n8\n\\U+901A\\U+98CE\n10\n0\n20\n0\n11\n10\n21\n0\n0\nENDSEC\n0\nEOF\n";
        let f = read_text(text).unwrap();
        assert!(f.layer("MOBILIÁRIO").is_some() && f.layer("A\\U+ZZ").is_some(), "{:?}", f.layers);
        let layers: Vec<&str> = f.entities.iter().map(|e| e.layer.as_str()).collect();
        assert_eq!(layers, ["MOBILIÁRIO", "通风"]);
    }

    #[test]
    fn the_layer_table_gives_each_layers_colour_linetype_weight_and_state_and_the_linetypes_their_dashes() {
        let tables = pairs(&[
            (0, "TABLE"),
            (2, "LTYPE"),
            (70, "2"),
            (0, "LTYPE"),
            (2, "DASHED"),
            (73, "2"),
            (40, "7.5"),
            (49, "5"),
            (49, "-2.5"),
            (0, "ENDTAB"),
            (0, "TABLE"),
            (2, "LAYER"),
            (70, "3"),
            (0, "LAYER"),
            (2, "WALLS"),
            (70, "0"),
            (62, "1"),
            (6, "DASHED"),
            (370, "50"),
            (0, "LAYER"),
            (2, "OFF"),
            (70, "0"),
            (62, "-3"),
            (0, "LAYER"),
            (2, "FROZEN"),
            (70, "1"),
            (420, "16711680"),
            (0, "ENDTAB"),
        ]);
        let d = read_text(&file("", &tables, "", &pairs(&[(0, "POINT"), (8, "WALLS"), (10, "1"), (20, "1")]))).unwrap();
        assert_eq!(d.linetypes, vec![Linetype { name: "DASHED".into(), dashes: vec![5.0, -2.5] }]);
        type Row<'a> = (&'a str, Color, &'a str, Option<f64>, bool, bool);
        let got: Vec<Row> = d.layers.iter().map(|l| (l.name.as_str(), l.color, l.linetype.as_str(), l.weight, l.off, l.frozen)).collect();
        assert_eq!(
            got,
            [
                ("WALLS", Color::Index(1), "DASHED", Some(0.5), false, false),
                ("OFF", Color::Index(3), "Continuous", None, true, false),
                ("FROZEN", Color::True(255, 0, 0), "Continuous", None, false, true),
            ]
        );
    }

    #[test]
    fn the_colour_index_is_the_standard_table() {
        assert_eq!(aci(1), Some(Rgb(255, 0, 0)));
        assert_eq!(aci(5), Some(Rgb(0, 0, 255)));
        assert_eq!(aci(7), None, "the ink");
        assert_eq!(aci(0), None, "by block");
        assert_eq!(aci(10), Some(Rgb(255, 0, 0)));
        assert_eq!(aci(11), Some(Rgb(255, 127, 127)), "pale red");
        assert_eq!(aci(12), Some(Rgb(204, 0, 0)));
        assert_eq!(aci(13), Some(Rgb(204, 102, 102)));
        assert_eq!(aci(19), Some(Rgb(76, 38, 38)));
        assert_eq!(aci(20), Some(Rgb(255, 63, 0)));
        assert_eq!(aci(50), Some(Rgb(255, 255, 0)));
        assert_eq!(aci(90), Some(Rgb(0, 255, 0)));
        assert_eq!(aci(130), Some(Rgb(0, 255, 255)));
        assert_eq!(aci(170), Some(Rgb(0, 0, 255)));
        assert_eq!(aci(210), Some(Rgb(255, 0, 255)));
        assert_eq!(aci(250), Some(Rgb(51, 51, 51)));
        assert_eq!(aci(255), Some(Rgb(255, 255, 255)));
        assert_eq!(Color::True(1, 2, 3).rgb(), Some(Rgb(1, 2, 3)));
        assert_eq!(Color::ByLayer.rgb(), None);
    }

    #[test]
    fn a_polylines_bulge_bends_its_segment_and_a_closed_one_closes() {
        let d = drawing(&pairs(&[
            (0, "LWPOLYLINE"),
            (90, "2"),
            (70, "0"),
            (10, "0"),
            (20, "0"),
            (42, "1"),
            (10, "100"),
            (20, "0"),
            (0, "LWPOLYLINE"),
            (90, "3"),
            (70, "1"),
            (10, "0"),
            (20, "0"),
            (10, "10"),
            (20, "0"),
            (10, "10"),
            (20, "10"),
        ]));
        let Shape::Polyline { pts, closed } = &d.entities[0].shape else { panic!("{:?}", d.entities[0]) };
        assert!(!closed);
        // A bulge of 1 is a half circle, counter-clockwise from (0, 0) to (100, 0): below the chord, round (50, 0).
        assert!(near(pts[0], P2(0.0, 0.0)) && near(pts[pts.len() - 1], P2(100.0, 0.0)), "{pts:?}");
        assert!(pts.iter().all(|p| (p.dist(P2(50.0, 0.0)) - 50.0).abs() < 1e-6), "{pts:?}");
        assert!(has_point_near(pts, P2(50.0, -50.0)), "{pts:?}");
        assert!(pts.len() > 10);
        assert_eq!(d.entities[1].shape, Shape::Polyline { pts: vec![P2(0.0, 0.0), P2(10.0, 0.0), P2(10.0, 10.0)], closed: true });
    }

    #[test]
    fn an_old_polyline_is_its_vertices_up_to_seqend() {
        let d = drawing(&pairs(&[
            (0, "POLYLINE"),
            (8, "A"),
            (66, "1"),
            (70, "1"),
            (0, "VERTEX"),
            (8, "A"),
            (10, "0"),
            (20, "0"),
            (0, "VERTEX"),
            (8, "A"),
            (10, "5"),
            (20, "0"),
            (0, "VERTEX"),
            (8, "A"),
            (10, "5"),
            (20, "5"),
            (0, "SEQEND"),
            (8, "A"),
            (0, "POINT"),
            (10, "9"),
            (20, "9"),
        ]));
        assert_eq!(
            shapes(&d),
            [&Shape::Polyline { pts: vec![P2(0.0, 0.0), P2(5.0, 0.0), P2(5.0, 5.0)], closed: true }, &Shape::Point(P2(9.0, 9.0))]
        );
    }

    #[test]
    fn a_block_is_placed_where_each_insert_puts_it_scaled_turned_and_arrayed_taking_its_layer_and_colour() {
        let blocks = pairs(&[
            (0, "BLOCK"),
            (8, "0"),
            (2, "DOOR"),
            (70, "0"),
            (10, "0"),
            (20, "0"),
            (0, "LINE"),
            (8, "0"),
            (62, "0"),
            (10, "0"),
            (20, "0"),
            (11, "10"),
            (21, "0"),
            (0, "CIRCLE"),
            (8, "GLASS"),
            (10, "0"),
            (20, "0"),
            (40, "1"),
            (0, "ENDBLK"),
        ]);
        let entities = pairs(&[
            (0, "INSERT"),
            (8, "DOORS"),
            (62, "3"),
            (2, "DOOR"),
            (10, "100"),
            (20, "100"),
            (41, "2"),
            (42, "2"),
            (50, "90"),
            (70, "2"),
            (71, "1"),
            (44, "50"),
            (45, "0"),
        ]);
        let d = read_text(&file("", "", &blocks, &entities)).unwrap();
        assert_eq!(d.entities.len(), 4, "{:?}", d.entities);
        let lines: Vec<&Entity> = d.entities.iter().filter(|e| matches!(e.shape, Shape::Line(..))).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!((lines[0].layer.as_str(), lines[0].color), ("DOORS", Color::Index(3)), "layer 0 and by block take the INSERT's");
        let Shape::Line(a, b) = lines[0].shape else { panic!() };
        assert!(near(a, P2(100.0, 100.0)) && near(b, P2(100.0, 120.0)), "scaled by 2, turned 90°: {a:?} {b:?}");
        let Shape::Line(a, b) = lines[1].shape else { panic!() };
        assert!(near(a, P2(100.0, 150.0)) && near(b, P2(100.0, 170.0)), "the second column, 50 along the turned x: {a:?} {b:?}");
        let circles: Vec<&Entity> = d.entities.iter().filter(|e| matches!(e.shape, Shape::Circle { .. })).collect();
        assert_eq!(circles[0].layer, "GLASS", "a block's own layer stays");
        assert_eq!(circles[1].shape, Shape::Circle { c: P2(100.0, 150.0), r: 2.0 });
    }

    #[test]
    fn a_block_in_a_block_is_placed_through_both_and_one_in_itself_stops_at_the_depth() {
        let blocks = pairs(&[
            (0, "BLOCK"),
            (2, "INNER"),
            (10, "0"),
            (20, "0"),
            (0, "POINT"),
            (10, "1"),
            (20, "0"),
            (0, "ENDBLK"),
            (0, "BLOCK"),
            (2, "OUTER"),
            (10, "0"),
            (20, "0"),
            (0, "INSERT"),
            (2, "INNER"),
            (10, "10"),
            (20, "0"),
            (0, "ENDBLK"),
            (0, "BLOCK"),
            (2, "SELF"),
            (10, "0"),
            (20, "0"),
            (0, "POINT"),
            (10, "0"),
            (20, "0"),
            (0, "INSERT"),
            (2, "SELF"),
            (10, "1"),
            (20, "0"),
            (0, "ENDBLK"),
        ]);
        let d = read_text(&file("", "", &blocks, &pairs(&[(0, "INSERT"), (2, "OUTER"), (10, "100"), (20, "0")]))).unwrap();
        assert_eq!(shapes(&d), [&Shape::Point(P2(111.0, 0.0))]);
        let d = read_text(&file("", "", &blocks, &pairs(&[(0, "INSERT"), (2, "SELF"), (10, "0"), (20, "0")]))).unwrap();
        assert_eq!(d.entities.len(), MAX_DEPTH, "{:?}", d.entities);
        assert_eq!(d.left_out.get(&format!("a block nested deeper than {MAX_DEPTH}")), Some(&1));
        let d = read_text(&file("", "", &blocks, &pairs(&[(0, "INSERT"), (2, "NOWHERE"), (10, "0"), (20, "0")]))).unwrap();
        assert_eq!(d.left_out.get("INSERT of a block the file doesn't define"), Some(&1));
        // A base point other than the origin: the block's base lands on the insertion point.
        let based = pairs(&[(0, "BLOCK"), (2, "B"), (10, "5"), (20, "5"), (0, "POINT"), (10, "5"), (20, "5"), (0, "ENDBLK")]);
        let d = read_text(&file("", "", &based, &pairs(&[(0, "INSERT"), (2, "B"), (10, "1"), (20, "2")]))).unwrap();
        assert_eq!(shapes(&d), [&Shape::Point(P2(1.0, 2.0))]);
    }

    #[test]
    fn a_table_is_drawn_from_its_block_at_its_insertion_point_and_alone_still_draws_something() {
        // AutoCAD keeps what a table looks like in an anonymous block (`*T…`): its grid as lines, its cells as text,
        // relative to the table's insertion point.
        let blocks = pairs(&[
            (0, "BLOCK"),
            (2, "*T1"),
            (10, "0"),
            (20, "0"),
            (0, "LINE"),
            (10, "0"),
            (20, "0"),
            (11, "40"),
            (21, "0"),
            (0, "TEXT"),
            (10, "1"),
            (20, "-4"),
            (40, "2.5"),
            (1, "Sala"),
            (0, "ENDBLK"),
        ]);
        let table = pairs(&[
            (0, "ACAD_TABLE"),
            (8, "QUADRO"),
            (100, "AcDbBlockReference"),
            (2, "*T1"),
            (10, "100"),
            (20, "50"),
            (100, "AcDbTable"),
            (11, "1"),
            (21, "0"),
            (91, "2"),
            (92, "1"),
            (141, "8"),
            (142, "40"),
        ]);
        let d = read_text(&file("", "", &blocks, &table)).unwrap();
        assert!(d.left_out.is_empty(), "{:?}", d.left_out);
        assert_eq!(d.entities.len(), 2, "{:?}", d.entities);
        assert!(d.entities.iter().all(|e| e.layer == "QUADRO"), "the block's entities on layer 0 take the table's");
        let b = union(d.entities.iter().map(|e| e.shape.bounds())).unwrap();
        assert!(b[0].0 >= 99.9 && b[1].0 <= 140.1 && b[1].1 <= 50.1 && b[0].1 >= 44.0, "{b:?}");
        assert!(
            d.entities
                .iter()
                .any(|e| matches!(&e.shape, Shape::Text { text, at, .. } if text == "Sala" && at.dist(P2(101.0, 46.0)) < 1e-9))
        );
        // A table whose block is missing says so; it never fails the file.
        let d = read_text(&file("", "", "", &table.replace("*T1", "*T9"))).unwrap();
        assert_eq!(d.left_out.get("INSERT of a block the file doesn't define"), Some(&1));
    }

    #[test]
    fn a_block_mirrored_or_stretched_keeps_its_arcs_as_arcs_only_while_they_stay_round() {
        let blocks = pairs(&[
            (0, "BLOCK"),
            (2, "A"),
            (10, "0"),
            (20, "0"),
            (0, "ARC"),
            (10, "0"),
            (20, "0"),
            (40, "1"),
            (50, "0"),
            (51, "90"),
            (0, "ENDBLK"),
        ]);
        // Mirrored in x: the quarter from east to north becomes the one from north to west.
        let d = read_text(&file("", "", &blocks, &pairs(&[(0, "INSERT"), (2, "A"), (10, "0"), (20, "0"), (41, "-1")]))).unwrap();
        assert_eq!(shapes(&d), [&Shape::Arc { c: P2(0.0, 0.0), r: 1.0, start: 90.0, end: 180.0 }]);
        // Stretched: no longer round, so it's points on the ellipse.
        let d = read_text(&file("", "", &blocks, &pairs(&[(0, "INSERT"), (2, "A"), (10, "0"), (20, "0"), (41, "2"), (42, "1")]))).unwrap();
        let Shape::Polyline { pts, closed: false } = &d.entities[0].shape else { panic!("{:?}", d.entities) };
        assert!(near(pts[0], P2(2.0, 0.0)) && near(pts[pts.len() - 1], P2(0.0, 1.0)), "{pts:?}");
        // An extrusion pointing down mirrors x too.
        let d = drawing(&pairs(&[(0, "LINE"), (10, "1"), (20, "2"), (11, "3"), (21, "4"), (210, "0"), (220, "0"), (230, "-1")]));
        assert_eq!(shapes(&d), [&Shape::Line(P2(-1.0, 2.0), P2(-3.0, 4.0))]);
    }

    #[test]
    fn text_keeps_its_words_height_angle_and_alignment_and_decodes_the_codes() {
        let d = drawing(&pairs(&[
            (0, "TEXT"),
            (10, "5"),
            (20, "5"),
            (40, "2.5"),
            (50, "30"),
            (1, "Room %%d %%c %%p %%% \\U+00E9 x"),
            (0, "TEXT"),
            (10, "0"),
            (20, "0"),
            (11, "8"),
            (21, "9"),
            (40, "1"),
            (72, "1"),
            (73, "3"),
            (1, "Centred"),
            (0, "TEXT"),
            (10, "1"),
            (20, "1"),
            (11, "8"),
            (21, "9"),
            (40, "1"),
            (72, "4"),
            (1, "Middle"),
            (0, "TEXT"),
            (10, "0"),
            (20, "0"),
            (40, "1"),
            (1, "   "),
        ]));
        assert_eq!(
            shapes(&d),
            [
                &Shape::Text {
                    at: P2(5.0, 5.0),
                    height: 2.5,
                    angle: 30.0,
                    text: "Room ° Ø ± % é x".into(),
                    align: Align { h: Horizontal::Left, v: Vertical::Baseline },
                    tag: None
                },
                &Shape::Text {
                    at: P2(8.0, 9.0),
                    height: 1.0,
                    angle: 0.0,
                    text: "Centred".into(),
                    align: Align { h: Horizontal::Center, v: Vertical::Top },
                    tag: None
                },
                &Shape::Text {
                    at: P2(8.0, 9.0),
                    height: 1.0,
                    angle: 0.0,
                    text: "Middle".into(),
                    align: Align { h: Horizontal::Center, v: Vertical::Middle },
                    tag: None
                },
            ]
        );
        assert_eq!(d.left_out.get("empty"), Some(&1), "blank text");
    }

    /// A file whose text is in a code page, as bytes: the header names the page, one TEXT holds the words as the page's bytes.
    fn codepage_file(page: &str, words: &[u8]) -> Vec<u8> {
        let mut f = format!(
            "0\nSECTION\n2\nHEADER\n9\n$DWGCODEPAGE\n3\n{page}\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nTEXT\n10\n0\n20\n0\n40\n2.5\n1\n"
        )
        .into_bytes();
        f.extend_from_slice(words);
        f.extend_from_slice(b"\n0\nENDSEC\n0\nEOF\n");
        f
    }

    fn is_the_words(words: &str) -> impl Fn(&Entity) -> bool + '_ {
        move |e| matches!(&e.shape, Shape::Text { text, align: Align { h: Horizontal::Left, v: Vertical::Baseline }, .. } if text == words)
    }

    #[test]
    fn a_file_in_the_korean_code_page_reads_its_hangul() {
        // "제1층", a floor's name as the issue shows it, in the bytes EUC-KR holds.
        let d = read(&codepage_file("ANSI_949", &[0xC1, 0xA6, b'1', 0xC3, 0xFE])).unwrap();
        assert!(d.entities.iter().any(is_the_words("제1층")), "{d:?}");
    }

    #[test]
    fn a_page_this_does_not_know_reads_latin1_and_a_utf8_file_its_own_words_whatever_the_header_says() {
        // A page without a decoder here keeps the Latin-1 it always had.
        let d = read(&codepage_file("DOS437", &[0xC1])).unwrap();
        assert!(d.entities.iter().any(is_the_words("Á")), "{d:?}");
        // A file of 2007 and later is UTF-8 even when its header names a page.
        let d = read(&codepage_file("ANSI_949", "제1층".as_bytes())).unwrap();
        assert!(d.entities.iter().any(is_the_words("제1층")), "{d:?}");
    }

    #[test]
    fn multi_line_text_is_a_text_a_line_stepped_down_from_its_attachment_point_without_its_formatting() {
        let d = drawing(&pairs(&[
            (0, "MTEXT"),
            (10, "0"),
            (20, "10"),
            (40, "3"),
            (71, "1"),
            (3, "{\\fArial|b1|i0;First} line\\P"),
            (1, "\\H1.5x;Second \\S1^2; \\A1;line"),
            (0, "MTEXT"),
            (10, "0"),
            (20, "0"),
            (40, "3"),
            (71, "8"),
            (11, "0"),
            (21, "1"),
            (1, "Up"),
        ]));
        let texts: Vec<(P2, &str, Align, f64)> = d
            .entities
            .iter()
            .map(|e| match &e.shape {
                Shape::Text { at, text, align, angle, .. } => (*at, text.as_str(), *align, *angle),
                s => panic!("{s:?}"),
            })
            .collect();
        // Top left at (0, 10): the first baseline a height down, the next 5/3 of a height further.
        assert_eq!(texts.len(), 3, "{texts:?}");
        assert!(near(texts[0].0, P2(0.0, 7.0)) && texts[0].1 == "First line", "{:?}", texts[0]);
        assert!(near(texts[1].0, P2(0.0, 2.0)) && texts[1].1 == "Second 1/2 line", "{:?}", texts[1]);
        assert_eq!(texts[0].2, Align { h: Horizontal::Left, v: Vertical::Baseline });
        // Bottom centre at the origin, turned to read upward: the one line's baseline is on the point.
        assert!(near(texts[2].0, P2(0.0, 0.0)), "{:?}", texts[2]);
        assert_eq!((texts[2].1, texts[2].2.h, texts[2].3), ("Up", Horizontal::Center, 90.0));
    }

    #[test]
    fn a_hatch_gives_its_boundaries_as_a_fill_from_a_polyline_path_or_from_edges() {
        let d = drawing(&pairs(&[
            (0, "HATCH"),
            (2, "SOLID"),
            (70, "1"),
            (91, "1"),
            (92, "2"),
            (72, "0"),
            (73, "1"),
            (93, "4"),
            (10, "0"),
            (20, "0"),
            (10, "10"),
            (20, "0"),
            (10, "10"),
            (20, "10"),
            (10, "0"),
            (20, "10"),
            (97, "0"),
            (98, "1"),
            (10, "5"),
            (20, "5"),
            (0, "HATCH"),
            (2, "ANSI31"),
            (70, "0"),
            (91, "1"),
            (92, "0"),
            (93, "2"),
            (72, "1"),
            (10, "0"),
            (20, "0"),
            (11, "10"),
            (21, "0"),
            (72, "2"),
            (10, "5"),
            (20, "0"),
            (40, "5"),
            (50, "0"),
            (51, "180"),
            (73, "1"),
            (97, "0"),
        ]));
        assert_eq!(d.entities.len(), 2, "{:?}", d.entities);
        assert_eq!(
            d.entities[0].shape,
            Shape::Fill { rings: vec![vec![P2(0.0, 0.0), P2(10.0, 0.0), P2(10.0, 10.0), P2(0.0, 10.0)]], solid: true }
        );
        let Shape::Fill { rings, solid: false } = &d.entities[1].shape else { panic!("{:?}", d.entities[1]) };
        assert_eq!(rings.len(), 1);
        assert!(near(rings[0][0], P2(0.0, 0.0)) && near(rings[0][1], P2(10.0, 0.0)), "{:?}", rings[0]);
        assert!(has_point_near(&rings[0], P2(5.0, 5.0)), "the arc's top: {:?}", rings[0]);
        assert!(rings[0].last().is_some_and(|p| !near(*p, P2(0.0, 0.0))), "the ring's end isn't its start again");
    }

    #[test]
    fn an_ellipse_and_a_spline_are_points_on_their_curves() {
        let d = drawing(&pairs(&[
            (0, "ELLIPSE"),
            (10, "0"),
            (20, "0"),
            (11, "10"),
            (21, "0"),
            (40, "0.5"),
            (41, "0"),
            (42, "6.283185307179586"),
            (0, "SPLINE"),
            (70, "8"),
            (71, "2"),
            (72, "6"),
            (73, "3"),
            (74, "0"),
            (40, "0"),
            (40, "0"),
            (40, "0"),
            (40, "1"),
            (40, "1"),
            (40, "1"),
            (10, "0"),
            (20, "0"),
            (10, "5"),
            (20, "10"),
            (10, "10"),
            (20, "0"),
            (0, "SPLINE"),
            (70, "0"),
            (71, "3"),
            (74, "2"),
            (11, "0"),
            (21, "0"),
            (11, "1"),
            (21, "1"),
        ]));
        let Shape::Polyline { pts, closed: true } = &d.entities[0].shape else { panic!("{:?}", d.entities[0]) };
        assert!(has_point_near(pts, P2(10.0, 0.0)) && has_point_near(pts, P2(0.0, 5.0)) && has_point_near(pts, P2(-10.0, 0.0)), "{pts:?}");
        assert_eq!(pts.len(), CURVE_STEPS, "a whole ellipse: its end isn't its start again");
        // A quadratic B-spline over one span is a Bézier: its middle is (p0 + 2 p1 + p2) / 4.
        let Shape::Polyline { pts, closed: false } = &d.entities[1].shape else { panic!("{:?}", d.entities[1]) };
        assert!(near(pts[0], P2(0.0, 0.0)) && near(pts[pts.len() - 1], P2(10.0, 0.0)), "{pts:?}");
        assert!(has_point_near(pts, P2(5.0, 5.0)), "{pts:?}");
        // With fit points only, the line through them.
        assert_eq!(d.entities[2].shape, Shape::Polyline { pts: vec![P2(0.0, 0.0), P2(1.0, 1.0)], closed: false });
    }

    #[test]
    fn a_dimension_draws_its_block_a_solid_fills_and_an_attribute_shows_unless_invisible() {
        let blocks = pairs(&[
            (0, "BLOCK"),
            (2, "*D1"),
            (10, "0"),
            (20, "0"),
            (0, "LINE"),
            (10, "0"),
            (20, "0"),
            (11, "1"),
            (21, "0"),
            (0, "ENDBLK"),
        ]);
        let entities = pairs(&[
            (0, "DIMENSION"),
            (2, "*D1"),
            (10, "0"),
            (20, "0"),
            (0, "SOLID"),
            (10, "0"),
            (20, "0"),
            (11, "10"),
            (21, "0"),
            (12, "0"),
            (22, "10"),
            (13, "10"),
            (23, "10"),
            (0, "ATTRIB"),
            (10, "0"),
            (20, "0"),
            (40, "1"),
            (1, "hidden"),
            (70, "1"),
            (0, "ATTRIB"),
            (10, "0"),
            (20, "0"),
            (40, "1"),
            (1, "shown"),
            (70, "0"),
            (0, "SEQEND"),
        ]);
        let d = read_text(&file("", "", &blocks, &entities)).unwrap();
        assert_eq!(d.entities.len(), 3, "{:?}", d.entities);
        assert_eq!(d.entities[0].shape, Shape::Line(P2(0.0, 0.0), P2(1.0, 0.0)));
        assert_eq!(
            d.entities[1].shape,
            Shape::Fill { rings: vec![vec![P2(0.0, 0.0), P2(10.0, 0.0), P2(10.0, 10.0), P2(0.0, 10.0)]], solid: true }
        );
        assert!(matches!(&d.entities[2].shape, Shape::Text { text, .. } if text == "shown"));
    }

    #[test]
    fn paper_space_and_the_kinds_not_drawn_are_left_out_and_counted() {
        let d = drawing(&pairs(&[
            (0, "POINT"),
            (10, "5"),
            (20, "5"),
            (0, "LINE"),
            (67, "1"),
            (10, "0"),
            (20, "0"),
            (11, "1"),
            (21, "1"),
            (0, "VIEWPORT"),
            (10, "0"),
            (20, "0"),
            (0, "XLINE"),
            (10, "0"),
            (20, "0"),
            (0, "XLINE"),
            (10, "0"),
            (20, "0"),
            (0, "CIRCLE"),
            (10, "0"),
            (20, "0"),
            (40, "0"),
        ]));
        assert_eq!(d.entities.len(), 1, "model space has something, so it alone comes in");
        assert!(!d.paper);
        let left: Vec<(&str, usize)> = d.left_out.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        assert_eq!(left, [("VIEWPORT", 1), ("XLINE", 2), ("empty", 1), ("paper space", 1)]);
    }

    #[test]
    fn a_drawing_with_nothing_in_model_space_comes_in_from_its_paper_space() {
        // A sheet of R12 and before: the drawing is in ENTITIES, marked paper space (67), with a viewport on an empty model.
        let sheet = pairs(&[
            (0, "LINE"),
            (67, "1"),
            (10, "0"),
            (20, "0"),
            (11, "420"),
            (21, "0"),
            (0, "VIEWPORT"),
            (67, "1"),
            (10, "0"),
            (20, "0"),
            (0, "XLINE"),
            (10, "0"),
            (20, "0"),
        ]);
        let header = pairs(&[(9, "$PEXTMIN"), (10, "0"), (20, "0"), (9, "$PEXTMAX"), (10, "420"), (20, "297")]);
        let d = read_text(&file(&header, "", "", &sheet)).unwrap();
        assert!(d.paper, "{:?}", d.left_out);
        assert_eq!(shapes(&d), [&Shape::Line(P2(0.0, 0.0), P2(420.0, 0.0))]);
        assert_eq!(d.extents, Some([P2(0.0, 0.0), P2(420.0, 297.0)]), "paper space's own extents");
        let left: Vec<(&str, usize)> = d.left_out.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        assert_eq!(left, [("VIEWPORT", 1), ("XLINE", 1)], "what model space left out is still said");
        // Of 2000 and later: the layout's entities are in the block `*Paper_Space`, none of them in ENTITIES.
        let block = pairs(&[
            (0, "BLOCK"),
            (2, "*Paper_Space"),
            (10, "0"),
            (20, "0"),
            (0, "CIRCLE"),
            (67, "1"),
            (10, "10"),
            (20, "10"),
            (40, "5"),
            (0, "ENDBLK"),
        ]);
        let d = read_text(&file("", "", &block, "")).unwrap();
        assert!(d.paper);
        assert_eq!(shapes(&d), [&Shape::Circle { c: P2(10.0, 10.0), r: 5.0 }]);
        // Nothing in either: nothing comes in, and the file isn't refused here (Import CAD says it draws nothing).
        let d = read_text(&file("", "", "", "")).unwrap();
        assert!(d.entities.is_empty() && !d.paper);
    }

    #[test]
    fn a_binary_file_a_file_that_isnt_dxf_and_a_file_cut_short_are_refused_and_say_why() {
        let e = read(b"AutoCAD Binary DXF\r\n\x1a\0\0\0").unwrap_err();
        assert!(e.contains("binary"), "{e}");
        let e = read(b"hello\nworld\n").unwrap_err();
        assert!(e.contains("line 1") && e.contains("group code"), "{e}");
        let e = read(b"0\nEOF\n").unwrap_err();
        assert!(e.contains("no ENTITIES"), "{e}");
        let e = read(b"0\nSECTION\n2\nENTITIES\n0\nLINE\n10\n").unwrap_err();
        assert!(e.contains("line 7") && e.contains("ends after"), "{e}");
        let e = read_text(&file("", "", "", &pairs(&[(0, "LINE"), (10, "nan"), (20, "0"), (11, "1"), (21, "1")]))).unwrap_err();
        assert!(e.contains("isn't a number"), "{e}");
        let e = read_text(&file("", "", "", &pairs(&[(0, "LINE"), (10, "1e300"), (20, "0"), (11, "1"), (21, "1")]))).unwrap_err();
        assert!(e.contains("past what a drawing holds"), "{e}");
        // Too big, before it's read: past 512 MB, which the largest real drawings' DXF (a DWG of 38 MB became 301 MB) fit in.
        assert_eq!(MAX_BYTES, 512 << 20);
        assert!(too_big(MAX_BYTES as u64).is_none());
        let e = too_big(MAX_BYTES as u64 + 1).unwrap_or_default();
        assert!(e.contains("bytes"), "{e}");
    }

    #[test]
    fn a_file_in_a_code_page_or_with_a_byte_order_mark_still_reads_and_blank_lines_are_passed_over() {
        let mut bytes = b"\xEF\xBB\xBF0\nSECTION\n2\nENTITIES\n\n0\nTEXT\n10\n0\n20\n0\n40\n1\n1\ncaf".to_vec();
        bytes.push(0xE9);
        bytes.extend_from_slice(b"\r\n0\nENDSEC\n0\nEOF\n\n\n");
        let d = read(&bytes).unwrap();
        assert!(matches!(&d.entities[0].shape, Shape::Text { text, .. } if text == "café"), "{:?}", d.entities);
        // Windows line ends throughout.
        let d = read_text(&file("", "", "", &pairs(&[(0, "POINT"), (10, "1"), (20, "2")])).replace('\n', "\r\n")).unwrap();
        assert_eq!(shapes(&d), [&Shape::Point(P2(1.0, 2.0))]);
    }

    #[test]
    fn hostile_counts_and_arrays_stop_at_the_bounds_rather_than_run_away() {
        // A count the vertices don't bear out is ignored.
        let d = drawing(&pairs(&[(0, "LWPOLYLINE"), (90, "1000000000"), (10, "0"), (20, "0"), (10, "1"), (20, "1")]));
        assert_eq!(shapes(&d), [&Shape::Polyline { pts: vec![P2(0.0, 0.0), P2(1.0, 1.0)], closed: false }]);
        // An array past what the drawing may draw is refused, not drawn for an hour.
        let blocks = pairs(&[(0, "BLOCK"), (2, "A"), (10, "0"), (20, "0"), (0, "POINT"), (10, "0"), (20, "0"), (0, "ENDBLK")]);
        let e = read_text(&file(
            "",
            "",
            &blocks,
            &pairs(&[(0, "INSERT"), (2, "A"), (10, "0"), (20, "0"), (70, "1000000"), (71, "1000000"), (44, "1"), (45, "1")]),
        ))
        .unwrap_err();
        assert!(e.contains("more than"), "{e}");
        // A block of a block of arrays that multiplies past the work bound is refused too.
        let blocks = pairs(&[
            (0, "BLOCK"),
            (2, "S"),
            (10, "0"),
            (20, "0"),
            (0, "INSERT"),
            (2, "S"),
            (10, "1"),
            (20, "0"),
            (70, "4"),
            (71, "4"),
            (44, "1"),
            (45, "1"),
            (0, "ENDBLK"),
        ]);
        let e = read_text(&file("", "", &blocks, &pairs(&[(0, "INSERT"), (2, "S"), (10, "0"), (20, "0")]))).unwrap_err();
        assert!(e.contains("more than"), "{e}");
        // A hatch whose counts outrun its values ends where they do.
        let d = drawing(&pairs(&[
            (0, "HATCH"),
            (91, "5"),
            (92, "2"),
            (72, "0"),
            (73, "1"),
            (93, "100000"),
            (10, "0"),
            (20, "0"),
            (10, "1"),
            (20, "0"),
            (10, "1"),
            (20, "1"),
        ]));
        assert_eq!(d.entities.len(), 1, "{:?}", d.entities);
        // A spline with knots that don't match its controls, and a degree past sense, draws nothing and breaks nothing.
        let d = drawing(&pairs(&[(0, "SPLINE"), (71, "99"), (40, "0"), (10, "0"), (20, "0"), (10, "1"), (20, "1")]));
        assert!(d.entities.is_empty());
        // Negative and zero scales, and a degenerate ellipse.
        let d = read_text(&file(
            "",
            "",
            &blocks,
            &pairs(&[
                (0, "INSERT"),
                (2, "S"),
                (10, "0"),
                (20, "0"),
                (41, "0"),
                (0, "ELLIPSE"),
                (10, "0"),
                (20, "0"),
                (11, "0"),
                (21, "0"),
                (40, "1"),
            ]),
        ))
        .unwrap();
        assert_eq!(d.left_out.get("empty"), Some(&2));
        // Scales that multiply past any number through nested blocks leave the shape out.
        let blocks = pairs(&[
            (0, "BLOCK"),
            (2, "BIG"),
            (10, "0"),
            (20, "0"),
            (0, "POINT"),
            (10, "1"),
            (20, "1"),
            (0, "INSERT"),
            (2, "BIG"),
            (10, "0"),
            (20, "0"),
            (41, "1e11"),
            (42, "1e11"),
            (0, "ENDBLK"),
        ]);
        let d = read_text(&file("", "", &blocks, &pairs(&[(0, "INSERT"), (2, "BIG"), (10, "0"), (20, "0")]))).unwrap();
        assert!(d.left_out.get("past what a drawing holds").is_some_and(|n| *n > 0), "{:?}", d.left_out);
        // Only the two finite insertions of the source point may survive expansion.
        let points: Vec<_> = d.entities.iter().map(|e| &e.shape).collect();
        assert_eq!(points, [&Shape::Point(P2(1.0, 1.0)), &Shape::Point(P2(1e11, 1e11))]);
    }
}
