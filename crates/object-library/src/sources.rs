//! Source discovery only returns candidates. Never follow a location supplied by
//! another process automatically. A file selection always precedes the reader.
use super::*;
use serde_json::{Value, json};

pub fn discover(port: Option<u16>) -> Result<Value> {
    if let Some(port) = port {
        #[cfg(feature = "live")]
        return live(port);
        #[cfg(not(feature = "live"))]
        return Err(format!("live library discovery is disabled (port {port})"));
    }
    let mut locations = Vec::new();
    #[cfg(target_os = "windows")]
    let roots: Vec<PathBuf> = std::env::var_os("ProgramFiles").into_iter().map(|p| PathBuf::from(p).join("Graphisoft")).collect();
    #[cfg(not(target_os = "windows"))]
    let roots = vec![PathBuf::from("/Applications/GRAPHISOFT")];
    for root in roots {
        let Ok(found) = root.read_dir() else { continue };
        for version in found.flatten().take(128) {
            let folder = version.path();
            let label = version.file_name().to_string_lossy().to_string();
            if !label.to_ascii_lowercase().starts_with("archicad ") || !version.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let Ok(entries) = folder.read_dir() else { continue };
            for entry in entries.flatten().take(512) {
                let Ok(kind) = entry.file_type() else { continue };
                let path = entry.path();
                let archive = |p: &Path| {
                    p.extension()
                        .and_then(|v| v.to_str())
                        .is_some_and(|x| x.eq_ignore_ascii_case("lcf") || x.eq_ignore_ascii_case("libpack"))
                };
                let supported = kind.is_file() && archive(&path)
                    || kind.is_dir() && path.read_dir().is_ok_and(|mut dir| dir.by_ref().take(512).flatten().any(|e| archive(&e.path())));
                if supported {
                    locations.push(json!({"installation":label,"name":entry.file_name().to_string_lossy(),"path":path}));
                }
            }
        }
    }
    locations.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    Ok(json!({"libraries":locations}))
}

#[cfg(feature = "live")]
fn live(port: u16) -> Result<Value> {
    use std::time::Duration;
    if !(19723..=19743).contains(&port) {
        return Err("select an Archicad automation port (19723..19743)".into());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(2)))
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .into();
    let request = |body: Value| -> Result<Value> {
        let reply = agent
            .post(format!("http://127.0.0.1:{port}/"))
            .header("Content-Type", "application/json")
            .send(body.to_string().as_bytes())
            .map_err(|e| format!("Archicad: {e}"))?;
        let mut bytes = Vec::new();
        reply.into_body().into_with_config().limit(4 << 20).reader().read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        let mut json: Value = serde_json::from_slice(&bytes).map_err(|_| "invalid Archicad response")?;
        json.get_mut("result").map(Value::take).ok_or_else(|| "Archicad command unavailable".into())
    };
    let product = request(json!({"command":"API.GetProductInfo"}))?;
    if product.get("version").is_none() {
        return Err("unknown Archicad version".into());
    }
    let response = request(json!({"command":"API.ExecuteAddOnCommand","parameters":{
        "addOnCommandId":{"commandNamespace":"TapirCommand","commandName":"GetLibraries"},"addOnCommandParameters":{}
    }}));
    let mut libraries = Vec::new();
    let mut notes = Vec::new();
    if let Ok(ref response) = response
        && let Some(entries) = response["addOnCommandResponse"]["libraries"].as_array()
    {
        for entry in entries.iter().take(1024) {
            let Some(path) =
                entry["path"].as_str().filter(|s| !s.is_empty() && s.len() <= 4096 && !s.starts_with("\\\\") && !s.starts_with("//"))
            else {
                continue;
            };
            let local = entry["type"] == "LocalLibrary";
            let builtin = entry["type"] == "BuiltInLibrary" && path.to_ascii_lowercase().ends_with(".lcf");
            if (local || builtin) && entry["available"] == true && Path::new(path).is_absolute() {
                libraries.push(json!({"name":entry["name"],"path":path,"type":entry["type"]}));
            }
        }
    } else {
        notes.push("Tapir GetLibraries unavailable. Select source files or a library folder.");
    }
    Ok(json!({"port":port,"product":product,"libraries":libraries,"notes":notes}))
}
