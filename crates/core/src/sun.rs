//! What `sun` has beside its part in `openarchistudio-model`.

use crate::commands::bad;
use crate::commands::num;
use crate::commands::only;
use crate::commands::string;
use crate::coordinates::Frame;
use crate::engine::Session;
pub use openarchistudio_exchange::sun::*;
use serde_json::Value;
use serde_json::json;

pub(crate) fn command(s: &mut Session, p: &Value) -> Result<Value, String> {
    let c = "sun";
    only(c, p, &["date", "time", "utc_offset_minutes", "latitude", "longitude"])?;
    let (year, day) =
        string(c, p, "date")?.as_deref().and_then(date).ok_or_else(|| bad(c, "date must be a valid Gregorian date in YYYY-MM-DD form"))?;
    let seconds =
        string(c, p, "time")?.as_deref().and_then(time).ok_or_else(|| bad(c, "time must be HH:MM or HH:MM:SS on a 24-hour clock"))?;
    let offset = num(c, p, "utc_offset_minutes")?.unwrap_or(0.0);
    if !(offset.fract() == 0.0 && (-840.0..=840.0).contains(&offset)) {
        return Err(bad(c, "utc_offset_minutes must be a whole number between -840 and 840"));
    }
    let latitude = num(c, p, "latitude")?;
    let longitude = num(c, p, "longitude")?;
    let (latitude, longitude) = match (latitude, longitude) {
        (Some(lat), Some(lon)) => {
            if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
                return Err(bad(c, "latitude must be from -90 to 90 and longitude from -180 to 180 degrees"));
            }
            (lat, lon)
        }
        (None, None) => {
            let [lon, lat, _] = s
                .model
                .frames()
                .convert([0.0; 3], Frame::Internal, Frame::Wgs84)
                .map_err(|why| bad(c, format!("the project position is unavailable ({why}). Give latitude and longitude together")))?;
            (lat, lon)
        }
        _ => return Err(bad(c, "give latitude and longitude together")),
    };
    let (year, day, seconds) = utc(year, day, seconds, offset as i32);
    let (azimuth, altitude) = position(year, day, seconds, latitude, longitude);
    Ok(json!({"azimuth": azimuth, "altitude": altitude, "latitude": latitude, "longitude": longitude}))
}
