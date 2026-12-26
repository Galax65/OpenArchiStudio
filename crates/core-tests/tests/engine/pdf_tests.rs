use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::pdf::*;
use openarchistudio_core::render::Drawing;
use openarchistudio_core::render::Prim;

#[test]
fn text_carrier_sheet_pdf_matches_flattened_fallback() {
    let mut s = Session::new();
    s.script(
        r#"text_type {"name": "2.5mm", "font": "IBM Plex Sans"}
            sheet {"name": "Lettering", "title_block": "none"}
            text {"view": "A101", "text": "Review note AV 123", "at": [30,40], "angle": 17}
            text {"view": "A101", "text": "TITLE A101", "at": [300,20]}"#,
    )
    .unwrap();
    let id = s.model.elements.iter().find(|(_, e)| matches!(e, openarchistudio_core::model::Element::Sheet(_))).unwrap().0;
    let d = openarchistudio_core::sheet::draw(&s.model, id).unwrap();
    assert_eq!(d.prims.iter().filter(|p| matches!(p, Prim::Text { .. })).count(), 2);
    let bytes = pdf(&[(&d, P2(420.0, 297.0))]);
    let mut plain = Drawing::new(d.view);
    for (i, p) in d.paint_prims() {
        plain.prims.push(p.clone());
        plain.parts.push(d.parts[i]);
    }
    assert_eq!(bytes, pdf(&[(&plain, P2(420.0, 297.0))]));
}

fn house() -> Drawing {
    let mut s = Session::new();
    s.script(r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}"#).unwrap();
    openarchistudio_core::render::plan(&s.model, 100000, 400, 300)
}

#[test]
fn a_file_of_two_pages_has_both_and_a_bookmark_each() {
    let d = house();
    let mut pages = vec![Page::new(&d, P2(80.0, 60.0)), Page::new(&d, P2(80.0, 60.0))];
    pages[0].title = Some("One".into());
    pages[1].title = Some("Two".into());
    let bytes = document(&pages, &Settings::default()).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(bytes.starts_with(b"%PDF-1.7"));
    assert_eq!(text.matches("/Type/Page/").count(), 2);
    assert!(text.contains("/Outlines"));
}

/// Read the metadata in the emitted bytes, not the settings that requested it. PDF/A-4 has no Info dictionary.
fn check_creator_producer(creator: Option<&str>, producer: Option<&str>) {
    let d = house();
    for (archive, version) in Archive::ALL.into_iter().map(|a| (a, Version::default())).chain([(Archive::None, Version::V20)]) {
        let mut input = serde_json::json!({"archive": archive, "version": version, "title": "Plan", "created": 1_700_000_000});
        if let Some(value) = creator {
            input["creator"] = value.into();
        }
        if let Some(value) = producer {
            input["producer"] = value.into();
        }
        let settings: Settings = serde_json::from_value(input).unwrap();
        let bytes = document(&[Page::new(&d, P2(80.0, 60.0))], &settings).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        // Follow the trailer's reference: an output intent also has an unrelated /Info string.
        let info = text.rsplit_once("/Info ").map(|(_, reference)| {
            let id = reference.split_whitespace().next().unwrap();
            let object = format!("\n{id} 0 obj\n");
            let body = text.split_once(&object).unwrap().1;
            body.split_once("\nendobj").unwrap().0
        });
        for (key, tag, expected) in [
            ("Creator", "xmp:CreatorTool", creator.unwrap_or("OpenArchiStudio").to_string()),
            (
                "Producer",
                "pdf:Producer",
                producer.map(str::to_string).unwrap_or_else(|| format!("OpenArchiStudio {}", env!("CARGO_PKG_VERSION"))),
            ),
        ] {
            if archive == Archive::A4 || version == Version::V20 || expected.trim().is_empty() {
                assert!(!info.unwrap_or_default().contains(&format!("/{key}")), "{archive:?}: no {key} in Info");
            } else {
                assert!(info.unwrap().contains(&format!("/{key}({expected})")), "{archive:?}: {key} in Info");
            }
            if expected.trim().is_empty() {
                assert!(!text.contains(&format!("<{tag}>")), "{archive:?}: no {tag} in XMP");
            } else {
                let escaped = expected.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                assert!(text.contains(&format!("<{tag}>{escaped}</{tag}>")), "{archive:?}: {tag} in XMP");
            }
        }
        if archive == Archive::A4 {
            assert!(info.is_none(), "PDF/A-4 has XMP only");
        }
    }
}

#[test]
fn creator_and_producer_default_in_info_and_xmp() {
    check_creator_producer(None, None);
    let settings: Settings = serde_json::from_value(serde_json::json!({"creator": null, "producer": null})).unwrap();
    assert_eq!(settings, Settings::default());
}

#[test]
fn empty_creator_and_producer_are_omitted_from_info_and_xmp() {
    check_creator_producer(Some(""), None);
    check_creator_producer(None, Some(""));
    check_creator_producer(Some(""), Some(""));
    check_creator_producer(Some(" \t\n"), None);
    check_creator_producer(None, Some(" \t\n"));
}

#[test]
fn custom_creator_and_producer_are_set_in_info_and_xmp() {
    check_creator_producer(Some(" Drawing tool "), None);
    check_creator_producer(None, Some(" Publishing tool "));
    check_creator_producer(Some("Drawing tool"), Some("Publishing tool"));
    check_creator_producer(Some("A & B <C>"), Some("X & Y <Z>"));
}

#[test]
fn an_archive_is_written_as_one_with_its_metadata_and_colour_profile() {
    let d = house();
    for (archive, version, part) in [
        (Archive::A1b, "%PDF-1.4", "<pdfaid:part>1</pdfaid:part>"),
        (Archive::A2b, "%PDF-1.7", "<pdfaid:part>2</pdfaid:part>"),
        (Archive::A3b, "%PDF-1.7", "<pdfaid:part>3</pdfaid:part>"),
        (Archive::A4, "%PDF-2.0", "<pdfaid:part>4</pdfaid:part>"),
    ] {
        let settings = Settings { archive, title: Some("Plan".into()), created: Some(1_700_000_000), ..Settings::default() };
        let bytes = document(&[Page::new(&d, P2(80.0, 60.0))], &settings).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(bytes.starts_with(version.as_bytes()), "{archive:?}");
        assert!(text.contains(part), "{archive:?} says it is one in its XMP");
        assert!(text.contains("/OutputIntents"), "{archive:?} has an output intent");
    }
}

#[test]
fn cut_marks_and_a_page_made_a_picture() {
    let d = house();
    let mut page = Page::new(&d, P2(80.0, 60.0));
    page.marks = vec![[P2(10.0, 0.0), P2(10.0, 8.0)]];
    page.picture = Some((2, 2, vec![255; 16]));
    let bytes = document_with(&[page], &Settings::default(), false).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("/Subtype/Image"));
    assert!(text.contains("0 w"), "the marks are hairlines");
    assert_eq!(text.lines().filter(|l| *l == "S").count(), 1, "the drawing isn't drawn as lines too");
}
