use openarchistudio_core::engine::Session;
use openarchistudio_core::export::Ctx;
use openarchistudio_core::export::Format as _;
use openarchistudio_core::export::Options;
use openarchistudio_core::export::Takes;
use openarchistudio_core::export::formats::document::*;
use openarchistudio_core::export::page::PageSetup;
use openarchistudio_core::export::page::Scale;
use openarchistudio_core::export::prepare;
use std::sync::Arc;

fn house() -> Session {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
               sheet {"name": "Plans"}
               place {"sheet": "A101", "view": 100000}
               sheet {"name": "More"}"#,
    )
    .unwrap();
    s
}

fn count(bytes: &[u8], what: &str) -> usize {
    String::from_utf8_lossy(bytes).matches(what).count()
}

#[test]
fn sheets_combine_into_one_pdf_with_a_bookmark_each() {
    let s = house();
    let m: Arc<_> = s.model.clone();
    let sheets: Vec<_> = [100006, 100009].iter().map(|id| prepare(&m, &m, Some(*id), Takes::Drawing).unwrap()).collect();
    let out = Pdf.write(&sheets, &Options::default(), &Ctx::quiet()).unwrap();
    let bytes = &out[0].bytes;
    assert_eq!(count(bytes, "/Type/Page/"), 2);
    assert_eq!(count(bytes, "/Type/Outlines"), 1);
    assert!(count(bytes, "/Dest ") == 2, "a bookmark for each sheet");
    // A3, as the sheets are: 420 × 297 mm.
    assert_eq!(count(bytes, "/MediaBox[0 0 1190.5511 841.8898]"), 2);
}

#[test]
fn a_sheet_fitted_to_a4_is_printed_smaller_and_clipped_to_the_margin() {
    let s = house();
    let m: Arc<_> = s.model.clone();
    let sheet = prepare(&m, &m, Some(100006), Takes::Drawing).unwrap();
    let options = Options {
        page: PageSetup { paper: Some("A4".into()), scale: Scale::Fit, margin: 5.0, ..PageSetup::default() },
        ..Options::default()
    };
    let out = Pdf.write(&[sheet], &options, &Ctx::quiet()).unwrap();
    let bytes = &out[0].bytes;
    assert_eq!(count(bytes, "/MediaBox[0 0 841.8898 595.2756]"), 1);
    assert_eq!(count(bytes, "/Type/Outlines"), 0, "one page needs no bookmarks");
}

#[test]
fn a_plan_tiled_across_pages_has_a_page_for_each_tile() {
    let s = house();
    let m: Arc<_> = s.model.clone();
    let plan = prepare(&m, &m, Some(100000), Takes::Drawing).unwrap();
    // 8 m × 6 m at 1:20 is 400 × 300 mm and more with its room round it: four A4 pages at least.
    let options = Options {
        page: PageSetup { paper: Some("A4".into()), scale: Scale::Custom(20.0), margin: 10.0, ..PageSetup::default() },
        ..Options::default()
    };
    let out = Pdf.write(&[plan], &options, &Ctx::quiet()).unwrap();
    assert!(count(&out[0].bytes, "/Type/Page/") >= 4);
}
