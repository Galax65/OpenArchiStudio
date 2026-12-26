use openarchistudio_core::pat::*;

#[test]
fn the_import_command_replies_with_the_first_few_left_out_and_the_count_of_all() {
    let mut s = openarchistudio_core::engine::Session::new();
    let text = format!("*Brick\n0,0,0,0,10\n{}", "*a\n".repeat(50_000));
    let r = s.execute("import_fill_patterns", &serde_json::json!({"text": text})).unwrap();
    assert_eq!(r["imported"], serde_json::json!(["Brick"]));
    assert_eq!(r["left_out_count"], 50_000);
    assert!(r["left_out"].as_array().map_or(usize::MAX, Vec::len) <= MAX_LEFT_OUT, "{}", r["left_out"].as_array().map_or(0, Vec::len));
    assert!(r.to_string().len() < 50_000, "{} bytes of reply", r.to_string().len());
    // The same names again, kept as the project has them: counted as left out, and listed up to the same most.
    let again: String = (0..300).map(|i| format!("*Brick\n0,0,0,0,{}\n*Tile{i}\n0,0,0,0,10\n", 10 + i)).collect();
    let r = s.execute("import_fill_patterns", &serde_json::json!({"text": again})).unwrap();
    assert_eq!(r["imported"].as_array().map_or(0, Vec::len), 300);
    assert_eq!(r["left_out_count"], 300);
    assert!(r["left_out"].as_array().map_or(usize::MAX, Vec::len) <= MAX_LEFT_OUT);
}
