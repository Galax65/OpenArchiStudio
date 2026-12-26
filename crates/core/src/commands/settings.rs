//! The project's units, halftone, how rooms are measured, and its georeference.

use super::*;

pub(super) fn units(s: &mut Session, p: &Value) -> R {
    let c = "units";
    only(
        c,
        p,
        &[
            "length",
            "decimals",
            "rounding",
            "signs",
            "area",
            "volume",
            "slope",
            "mass_density",
            "time",
            "speed",
            "currency",
            "decimal_style",
            "format",
        ],
    )?;
    let units = match string(c, p, "length")? {
        Some(name) => Units::from_name(&name).ok_or_else(|| bad(c, format!("`length` is mm, cm, m, in, ft or ft-in, not `{name}`")))?,
        None => s.model.units,
    };
    let decimals = match p.get("decimals") {
        // The places of one unit are not another's: new units start at their fewest.
        None => s.model.decimals.filter(|_| units == s.model.units),
        Some(Value::Null) => None,
        Some(v) => {
            let range = units.decimals().ok_or_else(|| {
                bad(
                    c,
                    format!(
                        "inches and feet-inches show sixteenths of an inch and take no `decimals`: use mm, cm, m or ft, or null, not {v}"
                    ),
                )
            })?;
            let d = v.as_u64().and_then(|d| u8::try_from(d).ok()).filter(|d| range.contains(d)).ok_or_else(|| {
                bad(
                    c,
                    format!(
                        "`decimals` is {} to {} in {} (null for the {} drawings show), not {v}",
                        range.start(),
                        range.end(),
                        units.name(),
                        units.fewest().unwrap_or(*range.start())
                    ),
                )
            })?;
            // The fewest are what none shows.
            Some(d).filter(|d| Some(*d) != units.fewest())
        }
    };
    // How many places before the point lengths round to: absent leaves it (and a change of units takes it away), null
    // resets it, 1, 2 or 3 round to the nearest 10, 100 or 1000.
    let rounding = match p.get("rounding") {
        None => s.model.rounding.filter(|_| units == s.model.units),
        Some(Value::Null) => None,
        Some(v) => {
            let n = v
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .filter(|n| (1..=6).contains(n))
                .ok_or_else(|| bad(c, format!("`rounding` is 1, 2 or 3 (to the nearest 10, 100 or 1000) up to 6, or null, not {v}")))?;
            Some(n)
        }
    };
    // Absent leaves the signs as they are; null resets them to each kind of value's own.
    let signs = match p.get("signs") {
        None => s.model.signs.clone(),
        Some(Value::Null) => None,
        Some(v) => {
            let positive = v
                .get("positive")
                .and_then(Value::as_str)
                .ok_or_else(|| bad(c, "`signs` is {positive: always|never, zero: signed|plain}, or null"))?;
            let zero = v
                .get("zero")
                .and_then(Value::as_str)
                .ok_or_else(|| bad(c, "`signs` is {positive: always|never, zero: signed|plain}, or null"))?;
            let mut signs = crate::dims::Signs::from_names(positive, zero).ok_or_else(|| {
                bad(c, format!("`signs` is `positive` always or never and `zero` signed or plain, not `{positive}`, `{zero}`"))
            })?;
            match v.get("suffix") {
                None => {}
                Some(value) => {
                    signs.suffix = value.as_bool().ok_or_else(|| bad(c, format!("`signs.suffix` is true or false, not {value}")))?;
                }
            }
            match v.get("text") {
                None | Some(Value::Null) => {}
                Some(value) => {
                    let text = value.as_str().ok_or_else(|| bad(c, format!("`signs.text` is text, not {value}")))?;
                    let text = text.trim();
                    if text.chars().count() > 12 || text.chars().any(char::is_control) {
                        return Err(bad(c, "`signs.text` is one line of up to 12 characters"));
                    }
                    signs.text = (!text.is_empty()).then(|| text.to_string());
                }
            }
            if v.as_object().is_some_and(|o| o.keys().any(|k| !matches!(k.as_str(), "positive" | "zero" | "suffix" | "text"))) {
                return Err(bad(c, "`signs` holds `positive`, `zero`, `suffix` and `text` alone"));
            }
            Some(signs)
        }
    };
    // The other kinds of value's units; absent leaves them, null resets them to what the length units imply.
    let mut display = s.model.display.clone();
    for key in ["area", "volume", "slope", "mass_density", "time", "speed"] {
        match p.get(key) {
            None => {}
            Some(Value::Null) => match key {
                "area" => display.area = None,
                "volume" => display.volume = None,
                "slope" => display.slope = None,
                "mass_density" => display.mass_density = None,
                "time" => display.time = None,
                "speed" => display.speed = None,
                _ => {}
            },
            Some(v) => {
                let named = v.as_str().ok_or_else(|| bad(c, format!("`{key}` is a unit's name, or null, not {v}")))?;
                match key {
                    "area" => {
                        display.area = Some(
                            crate::units::AreaUnit::from_name(named)
                                .ok_or_else(|| bad(c, format!("`area` is mm2, cm2, m2, in2 or ft2, not `{named}`")))?,
                        )
                    }
                    "volume" => {
                        display.volume = Some(
                            crate::units::VolumeUnit::from_name(named)
                                .ok_or_else(|| bad(c, format!("`volume` is mm3, cm3, m3, in3 or ft3, not `{named}`")))?,
                        )
                    }
                    "slope" => {
                        display.slope = Some(
                            crate::units::SlopeUnit::from_name(named)
                                .ok_or_else(|| bad(c, format!("`slope` is deg or percent, not `{named}`")))?,
                        )
                    }
                    "mass_density" => {
                        display.mass_density = Some(
                            crate::units::MassDensityUnit::from_name(named)
                                .ok_or_else(|| bad(c, format!("`mass_density` is kg-m3 or lb-ft3, not `{named}`")))?,
                        )
                    }
                    "time" => {
                        display.time = Some(
                            crate::units::TimeUnit::from_name(named)
                                .ok_or_else(|| bad(c, format!("`time` is s, min or h, not `{named}`")))?,
                        )
                    }
                    "speed" => {
                        display.speed = Some(
                            crate::units::SpeedUnit::from_name(named)
                                .ok_or_else(|| bad(c, format!("`speed` is m-s, km-h, ft-s or mph, not `{named}`")))?,
                        )
                    }
                    _ => return Err(bad(c, format!("`{key}` is not a unit"))),
                }
            }
        }
    }
    match p.get("currency") {
        None => {}
        Some(Value::Null) => display.currency = None,
        Some(v) => {
            let symbol = v.as_str().ok_or_else(|| bad(c, format!("`currency` is a symbol such as `$`, or null, not {v}")))?;
            if symbol.chars().count() > 8 {
                return Err(bad(c, "`currency` is a symbol of up to 8 characters"));
            }
            display.currency = Some(symbol.to_string());
        }
    }
    match p.get("decimal_style") {
        None => {}
        Some(Value::Null) => display.decimal_style = crate::units::DecimalStyle::default(),
        Some(v) => {
            let name = v.as_str().ok_or_else(|| bad(c, format!("`decimal_style` is a name such as `dot-comma`, not {v}")))?;
            display.decimal_style = crate::units::DecimalStyle::from_name(name)
                .ok_or_else(|| bad(c, format!("`decimal_style` is dot-comma, comma-dot, space-dot or none-dot, not `{name}`")))?;
        }
    }
    if let Some(v) = p.get("format") {
        let object = v
            .as_object()
            .ok_or_else(|| bad(c, "`format` is {quantity: length|area|volume|angle|slope|mass_density|time|speed|currency, …}"))?;
        let quantity = object.get("quantity").and_then(Value::as_str).and_then(crate::units::Quantity::from_name).ok_or_else(|| {
            bad(c, "`format` names `quantity`: length, area, volume, angle, slope, mass_density, time, speed or currency")
        })?;
        let o = display.options_mut(quantity);
        for key in [
            "show_units",
            "positive",
            "zero",
            "suppress_trailing_zeros",
            "suppress_zero_feet",
            "digit_grouping",
            "suppress_spaces",
            "rounding",
            "decimals",
            "symbol",
            "suffix",
            "text",
        ] {
            let Some(value) = object.get(key) else { continue };
            match key {
                "show_units" => {
                    o.show_units = match value {
                        Value::Null => None,
                        v => Some(v.as_bool().ok_or_else(|| bad(c, format!("`format.show_units` is true or false, not {v}")))?),
                    }
                }
                "positive" => {
                    o.positive = match value {
                        Value::Null => None,
                        v => Some(
                            crate::dims::PositiveSign::from_name(
                                v.as_str().ok_or_else(|| bad(c, format!("`format.positive` is always or never, not {v}")))?,
                            )
                            .ok_or_else(|| bad(c, format!("`format.positive` is always or never, not {v}")))?,
                        ),
                    }
                }
                "zero" => {
                    o.zero = match value {
                        Value::Null => None,
                        v => Some(
                            crate::dims::ZeroSign::from_name(
                                v.as_str().ok_or_else(|| bad(c, format!("`format.zero` is signed or plain, not {v}")))?,
                            )
                            .ok_or_else(|| bad(c, format!("`format.zero` is signed or plain, not {v}")))?,
                        ),
                    }
                }
                "rounding" => {
                    o.rounding = match value {
                        Value::Null => None,
                        v => Some(
                            v.as_u64()
                                .and_then(|n| u8::try_from(n).ok())
                                .filter(|n| (1..=6).contains(n))
                                .ok_or_else(|| bad(c, format!("`format.rounding` is 1 to 6 (before the point), or null, not {v}")))?,
                        ),
                    }
                }
                "decimals" => {
                    o.decimals = match value {
                        Value::Null => None,
                        v => Some(
                            v.as_u64()
                                .and_then(|n| u8::try_from(n).ok())
                                .filter(|n| *n <= 6)
                                .ok_or_else(|| bad(c, format!("`format.decimals` is 0 to 6, or null, not {v}")))?,
                        ),
                    }
                }
                "symbol" => {
                    o.symbol = match value {
                        Value::Null => None,
                        v => {
                            let t = v.as_str().ok_or_else(|| bad(c, format!("`format.symbol` is text, not {v}")))?;
                            if t.chars().count() > 12 || t.contains(['\n', '\r']) {
                                return Err(bad(c, "`format.symbol` is one line of up to 12 characters"));
                            }
                            Some(t.to_string())
                        }
                    }
                }
                "suffix" => {
                    o.suffix = match value {
                        Value::Null => false,
                        v => v.as_bool().ok_or_else(|| bad(c, format!("`format.suffix` is true or false, not {v}")))?,
                    }
                }
                "text" => {
                    o.text = match value {
                        Value::Null => None,
                        v => {
                            let t = v.as_str().ok_or_else(|| bad(c, format!("`format.text` is text, not {v}")))?;
                            let t = t.trim();
                            if t.chars().count() > 12 || t.chars().any(char::is_control) {
                                return Err(bad(c, "`format.text` is one line of up to 12 characters"));
                            }
                            (!t.is_empty()).then(|| t.to_string())
                        }
                    }
                }
                _ => {
                    let on = value.as_bool().ok_or_else(|| bad(c, format!("`format.{key}` is true or false, not {value}")))?;
                    match key {
                        "suppress_trailing_zeros" => o.suppress_trailing_zeros = on,
                        "suppress_zero_feet" => o.suppress_zero_feet = on,
                        "digit_grouping" => o.digit_grouping = on,
                        "suppress_spaces" => o.suppress_spaces = on,
                        _ => {}
                    }
                }
            }
        }
        if o == &crate::units::FormatOptions::default() {
            display.formats.remove(quantity.name());
        }
    }
    if units != s.model.units
        || decimals != s.model.decimals
        || rounding != s.model.rounding
        || signs != s.model.signs
        || display != s.model.display
    {
        let m = s.model_mut();
        (m.units, m.decimals, m.rounding, m.signs, m.display) = (units, decimals, rounding, signs, display);
    }
    Ok(json!({
        "length": s.model.units.name(),
        "decimals": s.model.decimals_shown(),
        "rounding": s.model.rounding,
        "signs": s.model.signs.clone(),
        "display": s.model.display,
    }))
}

pub(super) fn halftone(s: &mut Session, p: &Value) -> R {
    let c = "halftone";
    only(c, p, &["fade"])?;
    match p.get("fade") {
        v if absent(v) => {}
        Some(v) => {
            let fade = v
                .as_u64()
                .filter(|n| (1..=100).contains(n))
                .ok_or_else(|| bad(c, format!("`fade` is how far toward the paper halftone draws, 1 to 100 percent, not {v}")))?;
            let fade = u8::try_from(fade).unwrap_or(crate::graphics::HALFTONE);
            if fade != s.model.halftone {
                s.model_mut().halftone = fade;
            }
        }
        None => {}
    }
    Ok(json!({"fade": s.model.halftone}))
}

pub(super) fn room_area(s: &mut Session, p: &Value) -> R {
    let c = "room_area";
    only(c, p, &["at"])?;
    if p.get("at").is_some_and(|v| !v.is_string()) {
        return Err(bad(c, "`at` is centre, finish or wall"));
    }
    if let Some(name) = string(c, p, "at")? {
        let at = RoomArea::parse(&name).ok_or_else(|| bad(c, format!("`at` is centre, finish or wall, not `{name}`")))?;
        if at != s.model.room_area {
            let m = s.model_mut();
            m.room_area = at;
            if let Some(area) = at.uniform() {
                m.room_area_default = area;
            }
        }
    }
    Ok(json!({"at": s.model.room_area.name()}))
}

pub(super) fn georeference(s: &mut Session, p: &Value) -> R {
    let c = "georeference";
    const TEXTS: [&str; 5] = ["description", "geodetic_datum", "vertical_datum", "map_projection", "map_zone"];
    const NUMBERS: [&str; 5] = ["eastings", "northings", "height", "rotation", "scale"];
    let keys: Vec<&str> = ["crs", "clear"].into_iter().chain(TEXTS).chain(NUMBERS).collect();
    only(c, p, &[&keys[..], &["search", "limit"]].concat())?;
    // A map system found by its code, by the words of its name, or by a place: changing nothing.
    if let Some(text) = string(c, p, "search")? {
        let limit = match p.get("limit") {
            v if absent(v) => 20,
            Some(v) => {
                v.as_u64().filter(|n| (1..=500).contains(n)).ok_or_else(|| bad(c, format!("`limit` must be 1 to 500, got {v}")))? as usize
            }
            None => 20,
        };
        let found: Vec<Value> = crate::crs::search(&text, limit).iter().map(crate::crs::Info::json).collect();
        let places: Vec<Value> = crate::places::find(&text, limit).iter().map(crate::places::Place::json).collect();
        return Ok(json!({"found": found, "places": places}));
    }
    let given = keys.iter().filter(|k| **k != "clear").any(|k| !absent(p.get(*k)));
    match p.get("clear") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(true)) if !given => {
            if s.model.georeference.is_some() {
                s.model_mut().georeference = None;
            }
            return Ok(json!({"georeference": null}));
        }
        Some(Value::Bool(true)) => return Err(bad(c, "`clear` takes the georeference away, and nothing else with it")),
        Some(Value::Bool(false)) => {}
        Some(_) => return Err(bad(c, "`clear` is true or false")),
    }
    if given {
        // Any of its numbers makes one: a site needs no coordinate reference system.
        let mut g = s.model.site().clone();
        if let Some(crs) = string(c, p, "crs")? {
            g.crs = crs.trim().to_string();
            // A known EPSG code must be a map grid, and names itself where no description is given.
            if let Some(code) = crate::crs::code(&g.crs).filter(|code| crate::crs::known(*code)) {
                let map = crate::crs::lookup(code).map_err(|e| bad(c, e))?;
                if absent(p.get("description")) {
                    g.description = Some(map.name);
                }
            }
        }
        let mut texts = [&mut g.description, &mut g.geodetic_datum, &mut g.vertical_datum, &mut g.map_projection, &mut g.map_zone];
        for (key, field) in TEXTS.into_iter().zip(texts.iter_mut()) {
            if let Some(t) = string(c, p, key)? {
                **field = Some(t).filter(|t| !t.trim().is_empty());
            }
        }
        // Map coordinates run past the model's own (`num`'s `MAX_COORD`): `Georeference::check` bounds them.
        let mut numbers = [&mut g.eastings, &mut g.northings, &mut g.height, &mut g.rotation, &mut g.scale];
        for (key, field) in NUMBERS.into_iter().zip(numbers.iter_mut()) {
            if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
                **field = v.as_f64().filter(|x| x.is_finite()).ok_or_else(|| bad(c, format!("`{key}` must be a number, got {v}")))?;
            }
        }
        g.check().map_err(|e| bad(c, e))?;
        if s.model.site() != &g {
            s.model_mut().set_site(g);
        }
    }
    Ok(json!({"georeference": s.model.georeference}))
}
