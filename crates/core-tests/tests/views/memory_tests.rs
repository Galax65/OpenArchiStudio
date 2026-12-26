use openarchistudio_core::memory::*;
use serde_json::Value;

#[test]
fn a_metered_read_of_json_is_the_one_serde_json_makes() {
    let mut s = openarchistudio_core::engine::Session::new();
    s.script(openarchistudio_core::sample::SAMPLE).unwrap();
    let text = s.model.to_json().unwrap();
    assert_eq!(json(&text, &Budget::none()).unwrap(), serde_json::from_str::<Value>(&text).unwrap());
    let odd = r#"{"a": [1, -2, 18446744073709551615, -9223372036854775808, 1.5e300, 0.1, "xé\n", null, true, {}, []]}"#;
    assert_eq!(json(odd, &Budget::none()).unwrap(), serde_json::from_str::<Value>(odd).unwrap());
    for bad in ["", "{", "[1,]", "{} {}", "nul"] {
        assert_eq!(json(bad, &Budget::none()).unwrap_err(), serde_json::from_str::<Value>(bad).unwrap_err().to_string(), "{bad}");
    }
}
