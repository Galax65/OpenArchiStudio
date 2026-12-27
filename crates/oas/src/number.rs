//! Number fields in object labels. Import and later edits must produce identical lettering.

const UNSUPPORTED: &str = "unsupported number format";
const OUT_OF_RANGE: &str = "number outside the range of its unit";

/// A signed number with optional width, precision and unit, measured from SI units and degrees.
/// A second field can use the same value and format with the suffix ":extra" to display the
/// remaining digits or the fractional inches separately, for example as superscript.
pub fn dimension(format: &str, x: f64) -> Result<String, String> {
    let (format, extra) = format.strip_suffix(":extra").map_or((format, false), |s| (s, true));
    if !x.is_finite() || format.len() > 64 {
        return Err("invalid number or format".into());
    }
    let spec = Format::parse(format)?;
    let value = x.abs() * spec.multiplier()?;
    if !value.is_finite() {
        return Err(OUT_OF_RANGE.into());
    }
    let (mut text, rest, nonzero) = match spec.unit {
        "fi" | "ffi" => spec.inches(value)?,
        "dms" => (spec.degrees(value)?, String::new(), spec.ticks(value)? != 0),
        "surv" => {
            let angle = x.rem_euclid(360.);
            let (latitude, longitude, bearing) = match angle {
                a if a <= 90. => ('N', 'E', 90. - a),
                a if a <= 180. => ('N', 'W', a - 90.),
                a if a <= 270. => ('S', 'W', 270. - a),
                a => ('S', 'E', a - 270.),
            };
            (format!("{latitude} {} {longitude}", spec.degrees(bearing)?), String::new(), true)
        }
        "e" => {
            let precision = spec.precision;
            let written = format!("{value:.precision$e}");
            let (mantissa, exponent) = written.split_once('e').ok_or(UNSUPPORTED)?;
            let exponent = exponent.parse::<i32>().map_err(|_| UNSUPPORTED)?;
            (format!("{mantissa}e{exponent:+03}"), String::new(), value > 0.)
        }
        _ => spec.fixed(value)?,
    };
    if extra {
        return if matches!(spec.accuracy, 1..=4 | 7) { Ok(rest) } else { Err(UNSUPPORTED.into()) };
    }
    if spec.unit != "surv" {
        if x < 0. && nonzero {
            text.insert(0, '-');
        } else if spec.flags.contains('+') {
            text.insert(0, '+');
        } else if spec.flags.contains(' ') {
            text.insert(0, ' ');
        }
    }
    let width = spec.width;
    Ok(if spec.flags.contains('-') { format!("{text:<width$}") } else { format!("{text:>width$}") })
}

/// A decimal field consisting only of a possible minus sign, digits and
/// a decimal point. The importer can estimate its width as the value changes.
pub struct DecimalField {
    pub multiplier: f64,
    pub places: usize,
    pub trim_integers: bool,
}

pub fn decimal_field(format: &str) -> Option<DecimalField> {
    if format.len() > 64 {
        return None;
    }
    let spec = Format::parse(format).ok()?;
    // At least one digit, plus the point and every fractional digit when
    // the format keeps them even for integers. A shorter field never pads.
    let trim_integers = spec.flags.contains('~');
    let minimum = if spec.precision == 0 || trim_integers { 1 } else { 2 + spec.precision };
    if spec.width > minimum
        || !spec.flags.chars().all(|c| matches!(c, '-' | '~' | '0'))
        || matches!(spec.unit, "fi" | "ffi" | "fdi" | "e" | "dd" | "dms" | "surv" | "gr" | "rad" | "df" | "di")
    {
        return None;
    }
    Some(DecimalField { multiplier: spec.multiplier().ok()?, places: spec.precision, trim_integers })
}

struct Format<'a> {
    unit: &'a str,
    flags: &'a str,
    width: usize,
    precision: usize,
    accuracy: u8,
    zeros: u8,
}

impl<'a> Format<'a> {
    fn parse(format: &'a str) -> Result<Self, String> {
        let body = if format.is_empty() { "%.3m" } else { format }.strip_prefix('%').ok_or(UNSUPPORTED)?;
        let digits = |text: &str| text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
        let mut rest = body;
        let (mut accuracy, mut zeros) = (None, None);
        let mut all = false;
        while let Some(c) = rest.as_bytes().first() {
            match c {
                b'-' | b'+' | b' ' | b'#' | b'0' | b'~' | b'^' => {
                    all |= *c == b'0';
                    rest = &rest[1..];
                }
                b'*' if accuracy.is_none() => {
                    let Some(v @ b'0'..=b'7') = rest.as_bytes().get(1).copied() else { return Err(UNSUPPORTED.into()) };
                    accuracy = Some(v - b'0');
                    rest = &rest[2..];
                }
                b'[' if zeros.is_none() => {
                    let [_, v @ b'0'..=b'7', b']', ..] = rest.as_bytes() else { return Err(UNSUPPORTED.into()) };
                    zeros = Some(v - b'0');
                    rest = &rest[3..];
                }
                _ => break,
            }
        }
        let flags = &body[..body.len() - rest.len()];
        let (width, rest) = rest.split_at(digits(rest));
        let (decimals, unit) = match rest.strip_prefix('.').map(|tail| tail.split_at(digits(tail))) {
            Some(("", unit)) => ("0", unit),
            Some(parts) => parts,
            None => ("", rest),
        };
        let width = if width.is_empty() { 0 } else { width.parse::<usize>().ok().filter(|n| *n <= 100).ok_or(UNSUPPORTED)? };
        let default = match unit {
            "m" => 3,
            "e" => 6,
            "fi" | "ffi" => 1,
            _ => 2,
        };
        let precision = if decimals.is_empty() { default } else { decimals.parse::<usize>().map_err(|_| UNSUPPORTED)? };
        let accuracy = accuracy.unwrap_or(0);
        let fraction = matches!(unit, "fi" | "ffi");
        if zeros.is_some() && !matches!(unit, "fi" | "ffi" | "fdi")
            || fraction && (!precision.is_power_of_two() || precision > 256 || !matches!(accuracy, 0 | 7))
            || !fraction && (precision > 20 || accuracy == 7)
            || matches!(unit, "e" | "fdi" | "surv" | "dms") && accuracy != 0
            || matches!(unit, "dms" | "surv") && precision > 10
        {
            return Err(UNSUPPORTED.into());
        }
        let zeros = if all { 7 } else { zeros.unwrap_or(0) };
        Ok(Self { unit, flags, width, precision, accuracy, zeros })
    }

    fn multiplier(&self) -> Result<f64, String> {
        Ok(match self.unit {
            "" | "m" | "e" | "pt" | "sqm" | "cum" | "dd" | "dms" | "surv" => 1.,
            "dm" => 10.,
            "cm" => 100.,
            "mm" | "l" => 1000.,
            "sqcm" => 1e4,
            "sqmm" | "cucm" => 1e6,
            "cumm" => 1e9,
            "df" => 1. / 0.3048,
            "di" | "fi" | "ffi" | "fdi" => 1. / 0.0254,
            "sqf" => 1. / (0.3048 * 0.3048),
            "sqi" => 1. / (0.0254 * 0.0254),
            "cuy" => 1. / (0.9144 * 0.9144 * 0.9144),
            "cuf" => 1. / (0.3048 * 0.3048 * 0.3048),
            "cui" => 1. / (0.0254 * 0.0254 * 0.0254),
            "gal" => 1. / (231. * 0.0254 * 0.0254 * 0.0254),
            "gr" => 400. / 360.,
            "rad" => std::f64::consts::PI / 180.,
            _ => return Err(UNSUPPORTED.into()),
        })
    }

    fn fixed(&self, mut value: f64) -> Result<(String, String, bool), String> {
        let precision = self.precision;
        let mut extra = String::new();
        if self.accuracy != 0 {
            // *1..4 put a fraction of the last place in a second field. *5 and *6
            // round within the displayed places instead (multiples of 5 or 25).
            let step = match self.accuracy {
                1 => 0.5,
                2 => 0.25,
                3 => 0.1,
                4 => 0.01,
                5 => 5.,
                6 => 25.,
                _ => return Err(UNSUPPORTED.into()),
            };
            let scale = 10f64.powi(precision as i32);
            let rounded = (value * scale / step).round() * step;
            if !rounded.is_finite() {
                return Err(OUT_OF_RANGE.into());
            }
            if self.accuracy <= 4 {
                let digits = if matches!(self.accuracy, 1 | 3) { 1 } else { 2 };
                let formatted = format!("{rounded:.digits$}");
                let (whole, remaining) = formatted.split_once('.').ok_or(UNSUPPORTED)?;
                if remaining.bytes().any(|c| c != b'0') {
                    extra = remaining.to_owned();
                }
                value = whole.parse::<f64>().map_err(|_| UNSUPPORTED)? / scale;
            } else {
                value = rounded / scale;
            }
        }
        let mut text = format!("{value:.precision$}");
        let nonzero = !extra.is_empty() || text.bytes().any(|c| matches!(c, b'1'..=b'9'));
        if let Some((whole, part)) = text.split_once('.')
            && (self.flags.contains('#') || self.flags.contains('~') && part.bytes().all(|c| c == b'0'))
        {
            let part = part.trim_end_matches('0');
            text = if part.is_empty() { whole.to_owned() } else { format!("{whole}.{part}") };
        }
        if self.unit == "fdi" {
            // Split after rounding so 11.999 inches can become the next foot.
            let (whole, fraction) = text.split_at(text.find('.').unwrap_or(text.len()));
            let whole = whole.parse::<u64>().map_err(|_| OUT_OF_RANGE)?;
            let (mut prefix, show) = self.feet(whole, fraction.bytes().any(|c| matches!(c, b'1'..=b'9')));
            if show {
                prefix.push_str(&format!("{}{fraction}\"", whole % 12));
            }
            text = prefix;
        } else {
            text.push_str(match self.unit {
                "df" => "'",
                "di" => "\"",
                "dd" => "°",
                "gr" => "G",
                "rad" => "R",
                _ => "",
            });
        }
        Ok((text, extra, nonzero))
    }

    fn feet(&self, whole: u64, fraction: bool) -> (String, bool) {
        if self.unit == "fi" || (whole < 12 && self.flags.contains('#')) {
            return (String::new(), true);
        }
        let mut text = format!("{}'", whole / 12);
        let show = !whole.is_multiple_of(12) || fraction || self.zeros & 2 != 0;
        if show {
            text.push('-');
        }
        (text, show)
    }

    fn inches(&self, value: f64) -> Result<(String, String, bool), String> {
        let mut denominator = self.precision as u64;
        let ticks = rounded_ticks(value, denominator)?;
        let whole = ticks / denominator;
        let mut remainder = ticks % denominator;
        let (mut result, show) = self.feet(whole, remainder != 0);
        let mask = if self.unit == "fi" || whole < 12 && self.flags.contains('#') { 1 } else { 4 };
        let whole = if self.unit == "fi" { whole } else { whole % 12 };
        let mut extra = String::new();
        if show {
            let integer = whole != 0 || self.zeros & mask != 0 || remainder == 0;
            if integer {
                result.push_str(&whole.to_string());
            }
            if remainder > 0 {
                while remainder.is_multiple_of(2) {
                    denominator /= 2;
                    remainder /= 2;
                }
                if integer {
                    result.push(' ');
                }
                let target = if self.accuracy == 7 { &mut extra } else { &mut result };
                target.push_str(&format!("{remainder}/{denominator}\""));
            } else {
                result.push('"');
            }
        }
        Ok((result, extra, ticks != 0))
    }

    fn ticks(&self, value: f64) -> Result<u64, String> {
        let scale = match self.precision {
            0 => 1,
            1 => 60,
            n => 3600 * 10u64.pow(n as u32 - 2),
        };
        rounded_ticks(value, scale)
    }

    fn degrees(&self, value: f64) -> Result<String, String> {
        let ticks = self.ticks(value)?;
        if self.precision == 0 {
            return Ok(format!("{ticks}°"));
        }
        let digits = self.precision.saturating_sub(2);
        let scale = 10u64.pow(digits as u32);
        let minutes = if self.precision == 1 { ticks } else { ticks / scale / 60 };
        let mut result = format!("{}°{:02}'", minutes / 60, minutes % 60);
        if self.precision >= 2 {
            result.push_str(&format!("{:02}", ticks / scale % 60));
            if digits != 0 {
                result.push_str(&format!(".{:0digits$}", ticks % scale));
            }
            result.push('"');
        }
        Ok(result)
    }
}

fn rounded_ticks(value: f64, scale: u64) -> Result<u64, String> {
    let ticks = (value * scale as f64).round();
    if ticks >= u64::MAX as f64 { Err(OUT_OF_RANGE.into()) } else { Ok(ticks as u64) }
}

#[cfg(test)]
mod tests {
    use super::{decimal_field, dimension};

    #[test]
    fn plan_text_str_uses_angle_subdivisions_and_bearings() {
        for (spec, value, expected) in [
            ("%.3dd", 88.657, "88.657°"),
            ("%.1dms", 88.657, "88°39'"),
            ("%.2dms", 88.657, "88°39'25\""),
            ("%.2dms", -12.999999, "-13°00'00\""),
            ("%.4gr", 88.657, "98.5078G"),
            ("%rad", 88.657, "1.55R"),
            ("%.2surv", 88.657, "N 1°20'35\" E"),
            ("%.2surv", -135., "S 45°00'00\" W"),
        ] {
            assert_eq!(dimension(spec, value).as_deref(), Ok(expected), "{spec}");
        }
    }

    #[test]
    fn plan_text_str_rounds_in_the_selected_unit_and_respects_inch_flags() {
        for (spec, value, expected) in [
            ("%*5.4m", 0.34278, "0.3430"),
            ("%*6.2sqm", 3.42, "3.50"),
            ("%.2pt", 0.345678, "0.35"),
            ("%#[1].16ffi", 0.0254 * 0.75, "0 3/4\""),
            ("%[2].16ffi", 0.3048, "1'-0\""),
            ("%[4].16ffi", 0.0254 * 12.75, "1'-0 3/4\""),
            ("%#.16ffi", 0.0254 * 0.75, "3/4\""),
        ] {
            assert_eq!(dimension(spec, value).as_deref(), Ok(expected), "{spec}");
        }
        for invalid in ["%[8].16ffi", "%[1.16fi", "%[2].1m", "%[2][4].16ffi", "%*5*6.2sqm", "%3.101dms"] {
            assert!(dimension(invalid, 1.).is_err(), "{invalid}");
        }
    }

    #[test]
    fn plan_text_measure_decimal_columns_parse_the_same_display_units() {
        let area = decimal_field("%~0.2sqm").unwrap();
        assert_eq!((area.multiplier, area.places, area.trim_integers), (1., 2, true));
        let distance = decimal_field("%.1mm").unwrap();
        assert_eq!((distance.multiplier, distance.places, distance.trim_integers), (1000., 1, false));
        for format in ["%1.0", "%-1.0"] {
            assert_eq!(decimal_field(format).unwrap().places, 0);
            for value in [0., 9., 10., -11.] {
                assert_eq!(dimension(format, value).unwrap(), dimension("%.0", value).unwrap());
            }
        }
        for other in ["%2.0", "%-2.0", "%.16ffi", "%*1.1m:extra", "%#0.2", "%+3.1", "%.2e", "%.2dms", "%.1unknown"] {
            assert!(decimal_field(other).is_none(), "{other}");
        }
    }

    #[test]
    fn plan_text_measure_decimal_columns_only_count_guaranteed_fractional_digits() {
        for format in ["%3.2", "%4.2", "%-4.2"] {
            assert_eq!(decimal_field(format).unwrap().places, 2);
            for value in [0., 1., 9.99, -10.25] {
                assert_eq!(dimension(format, value).unwrap(), dimension("%.2", value).unwrap());
            }
        }
        for format in ["%~4.2", "%5.2"] {
            assert!(decimal_field(format).is_none());
            assert!(dimension(format, 0.).unwrap().starts_with(' '));
        }
    }

    #[test]
    fn plan_text_formats_display_units_and_carries_after_rounding() {
        for (spec, value, expected) in [
            ("%m", 1.2346, "1.235"),
            ("%~.2mm", 1.23, "1230"),
            ("%+.2e", 0.125, "+1.25e-01"),
            ("%0.16ffi", 0.0254 * 13.625, "1'-1 5/8\""),
            ("%0.16ffi", 0.0254 * 23.999, "2'-0\""),
            ("%0.64fi", -0.0254 * 2.375, "-2 3/8\""),
            ("% .3fdi", 0.0254 * 13.125, " 1'-1.125\""),
        ] {
            assert_eq!(dimension(spec, value).as_deref(), Ok(expected), "{spec}");
        }
        for invalid in ["%0.0fi", "%0.3ffi", "%.9999mm", "%999999.0", "%*91.0m"] {
            assert!(dimension(invalid, 1.).is_err(), "{invalid}");
        }
    }
}
