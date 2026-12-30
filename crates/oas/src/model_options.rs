//! Display settings contributed by a library. Only values and labels
//! are retained in a project. No script is needed to edit a choice.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Library {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub guid: String,
    pub revision: String,
    pub fields: Vec<Field>,
}

/// Display the options with the editor's own controls. Choice order comes
/// from the panel, while values stay in the parameter's units and type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    PictureMenu,
    TextMenu,
    PictureRadio,
    PictureToggle,
    CheckBox,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub name: String,
    pub kind: String,
    pub hidden: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tooltip: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<Control>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
    pub rows: u32,
    pub columns: u32,
    pub values: Vec<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub value: Value,
    pub label: String,
}

/// One combination's source table, valid only during library reading.
/// Both working windows and any number of saved views can share it.
#[derive(Default)]
pub struct ProjectLibrary<'a> {
    pub id: u128,
    pub model: bool,
    pub plan: bool,
    pub table: &'a [u8],
    pub library: Library,
}

impl Field {
    pub fn valid(&self) -> bool {
        if self.name.is_empty()
            || self.name.len() > 96
            || self.label.encode_utf16().count() > 512
            || self.group.encode_utf16().count() > 512
            || self.tooltip.encode_utf16().count() > 512
            || self.control.is_some_and(|control| {
                self.rows != 0
                    || match control {
                        Control::PictureToggle | Control::CheckBox => self.kind != "yesno",
                        Control::PictureMenu | Control::TextMenu | Control::PictureRadio => self.choices.is_empty(),
                    }
            })
            || self.choices.len() > 256
            || !self.choices.is_empty() && self.rows != 0
            || self.rows == 0 && self.columns != 0
            || u64::from(self.rows.max(1)) * u64::from(self.columns.max(1)) != self.values.len() as u64
        {
            return false;
        }
        let typed = |v: &Value| match self.kind.as_str() {
            "text" => v.as_str().is_some_and(|s| s.encode_utf16().count() <= 4096),
            "yesno" => v.is_boolean(),
            "number" | "angle" | "length" => v.as_f64().is_some_and(f64::is_finite),
            "integer" | "line_style" | "material" | "fill_pattern" | "pen" | "building_material" | "profile" => {
                v.as_i64().is_some_and(|n| i32::try_from(n).is_ok())
            }
            _ => false,
        };
        let member = |v: &Value| self.choices.is_empty() || self.choices.iter().any(|entry| entry.value == *v);
        self.values.iter().all(|v| typed(v) && member(v))
            && self.choices.iter().enumerate().all(|(i, entry)| {
                typed(&entry.value)
                    && entry.label.encode_utf16().count() <= 512
                    && self.choices[..i].iter().all(|previous| previous.value != entry.value)
            })
    }
}

#[test]
fn library_globals_require_typed_unique_choices_including_the_saved_value() {
    use serde_json::json;
    let field = Field {
        name: "detail".into(),
        kind: "integer".into(),
        values: vec![json!(1)],
        choices: vec![Choice { value: json!(1), label: "Outline".into() }, Choice { value: json!(3), label: "Fine".into() }],
        ..Field::default()
    };
    assert!(field.valid());
    for bad in [json!("1"), json!(1.5), json!(false), json!(1)] {
        let mut f = field.clone();
        f.choices[1].value = bad;
        assert!(!f.valid());
    }
    let missing = Field { values: vec![json!(4)], ..field };
    assert!(!missing.valid());
}

#[test]
fn library_globals_control_is_typed_and_survives_saving() {
    use serde_json::json;
    let mut field = Field {
        name: "switch".into(),
        kind: "yesno".into(),
        control: Some(Control::PictureToggle),
        tooltip: "Show outline".into(),
        values: vec![json!(true)],
        ..Field::default()
    };
    assert!(field.valid());
    let saved = serde_json::to_value(&field).unwrap();
    assert_eq!(saved["control"], "picture_toggle");
    assert_eq!(serde_json::from_value::<Field>(saved).unwrap(), field);
    field.control = Some(Control::PictureRadio);
    assert!(!field.valid());
    field.choices = vec![Choice { value: json!(true), label: "On".into() }, Choice { value: json!(false), label: "Off".into() }];
    assert!(field.valid());
    field.tooltip = "x".repeat(513);
    assert!(!field.valid());
}
