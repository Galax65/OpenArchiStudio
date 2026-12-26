//! What `dims` has for the crates below `openarchistudio-model`, which holds the rest of it.

use crate::units::Units;
use serde::Deserialize;
use serde::Serialize;

/// How a project writes the sign of a positive value: `+` before it, or nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PositiveSign {
    #[default]
    Always,
    Never,
}

impl PositiveSign {
    pub const ALL: [PositiveSign; 2] = [PositiveSign::Always, PositiveSign::Never];

    pub fn name(self) -> &'static str {
        match self {
            PositiveSign::Always => "always",
            PositiveSign::Never => "never",
        }
    }

    pub fn from_name(name: &str) -> Option<PositiveSign> {
        PositiveSign::ALL.into_iter().find(|s| s.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// How a project writes zero: `±0`, or plain `0`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ZeroSign {
    #[default]
    Signed,
    Plain,
}

impl ZeroSign {
    pub const ALL: [ZeroSign; 2] = [ZeroSign::Signed, ZeroSign::Plain];

    pub fn name(self) -> &'static str {
        match self {
            ZeroSign::Signed => "signed",
            ZeroSign::Plain => "plain",
        }
    }

    pub fn from_name(name: &str) -> Option<ZeroSign> {
        ZeroSign::ALL.into_iter().find(|s| s.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// The sign a project writes throughout its drawings and fields; none, each kind of value keeps its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Signs {
    pub positive: PositiveSign,
    pub zero: ZeroSign,
    /// Whether the sign goes after the number, as Dutch elevations write it: `3000+P`, `800-P`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub suffix: bool,
    /// Text written just after the sign, such as `P`; none, nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl Signs {
    /// `always`/`never` and `signed`/`plain`, as a command names them.
    pub fn from_names(positive: &str, zero: &str) -> Option<Signs> {
        Some(Signs { positive: PositiveSign::from_name(positive)?, zero: ZeroSign::from_name(zero)?, ..Signs::default() })
    }
}

/// A length in `units`, to `decimals` places after the point in mm, cm, m or decimal feet; else as the units show it.
pub fn rounded(units: Units, decimals: Option<u8>, mm: f64) -> String {
    let Some(places) = decimals else { return units.length(mm) };
    let (per, mark) = match units {
        Units::Millimetres => (1.0, ""),
        Units::Centimetres => (10.0, ""),
        Units::Metres => (1000.0, ""),
        Units::Feet => (304.8, "'"),
        // Inches and feet and inches round to sixteenths.
        Units::Inches | Units::FeetInches => return units.length(mm),
    };
    let x = mm / per;
    let k = 10f64.powi(i32::from(places));
    let scaled = x * k;
    // Half a place rounds away from zero, whatever the platform's floating point makes of it.
    let rounded = if scaled == 0.0 { 0.0 } else { (scaled + scaled.signum() * 1e-9).round() };
    format!("{:.*}{mark}", usize::from(places), rounded / k + 0.0)
}
