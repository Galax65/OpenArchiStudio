//! The bridge (issue 41): how an agent works on the project a window has open. The window, started with `--control PORT`,
//! listens on a local port; `openarchistudio-cli mcp --connect` is the MCP server of a headless session, and with a port it runs
//! its tools on the window's session instead. One JSON request a line, one JSON reply a line:
//!
//! - `{"token": T, "op": "hello"}` asks which app is there, what project it has open and whether agents may only read it;
//! - `{"token": T, "op": "execute", "command": "wall", "params": {...}}` runs a command, as `Session::execute` does;
//! - `{"token": T, "op": "script", "text": "...", "atomic": false}` runs a script (`Session::script`, or all or nothing);
//!   with `"dry_run": true` it is tried and taken back, and the reply says what it would do (`Session::script_dry_run`);
//! - `{"token": T, "op": "lifecycle", "action": "save|new|open", "file": "/home/u/house.arch"}` saves, creates or opens a
//!   project file: the one narrow door through which an agent may replace the project, with the current one auto-saved first;
//! - `{"token": T, "op": "catalog"}` is the command catalog, with the window's plugin commands (`Session::catalog`);
//! - `{"token": T, "op": "context"}` reads the desktop selection and active view, answered by the window in its frame;
//! - `{"token": T, "op": "windows"}` lists what the window shows: its bars, palettes, views and dialogs, by name;
//! - `{"token": T, "op": "screenshot", "of": "Properties", "area": [x, y, width, height], "max_size": 1600, "wait_ms": 0}` is a
//!   picture of the window, or of a part of it ([`Shot`]), as PNG in base64. The window writes no file: whoever asked does.
//!
//! `execute` and `script` may say `"read_only": true`: the agent's side asks to only read (`openarchistudio-cli mcp --connect
//! --read-only`). The reply is `{"ok": value}` or `{"error": text}`. The token is made when the window starts and kept in a file
//! only the user can read ([`Entry`]), so another user's process on the machine, or a web page that tries the port, is turned
//! away. An agent never replaces the window's project ([`REFUSED`]), and while the user lets agents only read it
//! ([`Access::Read`]) the session runs its requests read-only ([`Session::reading`]): what would change the project is refused,
//! however it is asked. This is the engine's side: the parts that need a thread or a window are in the apps.

use crate::engine::REPLACES;
use crate::engine::Session;
use crate::engine::find;
use crate::favorites;
use serde_json::Value;
use serde_json::json;
use std::io;
use std::path::Path;
use std::path::PathBuf;

/// The longest request line read: a script of a whole building is a few megabytes.
pub const MAX_LINE: usize = 16 << 20;

/// What a window's agent may not do to its project: replace it. It is the user's, and the window starts another or opens one by
/// its own menus, which ask about unsaved changes first.
pub const REFUSED: &[&str] = REPLACES;

/// What the window lets its agents do to its project: change it, as the user does, or only read it (File > Settings > Agents,
/// Allow agents to edit this project).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Edit,
    Read,
}

/// What a refusal says lets the window's agents edit, when the window lets them only read.
pub const LET_EDIT: &str = "the user lets agents edit it in the window, with File > Settings > Agents > Allow agents to edit this project";

/// What a refusal says when the agent's own side asked to only read.
pub const ASKED: &str =
    "this agent's connection asked to only read it (openarchistudio-cli mcp --connect --read-only): connect without --read-only to edit";

/// The file the window leaves its port and token in, in the folder of the user's favorites.
pub const FILE: &str = "bridge.json";

/// A headless session has neither a desktop selection nor an active view.
pub const NO_CONTEXT: &str =
    "desktop context requires a connected window: start OpenArchiStudio --control 0 and use openarchistudio-cli mcp --connect";

/// Only the desktop has windows to list and to take pictures of.
pub const NO_PICTURES: &str = "pictures of the window need the desktop: start OpenArchiStudio --control 0, then use \
     openarchistudio-cli screenshot or openarchistudio-cli mcp --connect";

/// The sides a picture may be asked to be held to, in pixels.
pub const PICTURE_SIDE: std::ops::RangeInclusive<u32> = 16..=16_384;

/// The longest a picture may be asked to wait, in milliseconds.
pub const MAX_WAIT: u64 = 10_000;

/// The furthest an area's numbers go, in points: past any window.
const MAX_POINTS: f64 = 100_000.0;

/// A picture of the desktop's window, as it is asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shot {
    /// What it is of: a name or a title `windows` lists, `dialog` for the one in front, `view` for the active one, or `all` for
    /// every window of the app, each a picture. The main window whole without one.
    pub of: Option<String>,
    /// Only this much of it: x, y, width and height from its top left corner, in points.
    pub area: Option<[f64; 4]>,
    /// The most pixels either side of a picture has: a bigger one is made smaller.
    pub max_size: Option<u32>,
    /// How long the window goes on first, in milliseconds: for a view still being made.
    pub wait_ms: u64,
}

impl Shot {
    /// The request that asks for it, without a token.
    pub fn request(&self) -> Value {
        json!({"op": "screenshot", "of": self.of, "area": self.area, "max_size": self.max_size, "wait_ms": self.wait_ms})
    }

    /// Reads the picture asked for in `o`: a request, or the arguments of a tool.
    pub fn read(o: &serde_json::Map<String, Value>) -> Result<Shot, String> {
        let given = |key: &str| o.get(key).filter(|v| !v.is_null());
        let of = match given("of") {
            None => None,
            Some(Value::String(s)) if s.chars().count() <= 1024 => Some(s.clone()),
            Some(_) => return Err("`of` is text of at most 1024 characters: a name `windows` lists".into()),
        };
        let area = match given("area") {
            None => None,
            Some(v) => {
                let numbers: Option<Vec<f64>> = v.as_array().and_then(|a| a.iter().map(Value::as_f64).collect());
                let area = numbers.and_then(|n| <[f64; 4]>::try_from(n).ok());
                let fits = |[x, y, w, h]: &[f64; 4]| {
                    [x, y, w, h].iter().all(|n| n.is_finite() && n.abs() <= MAX_POINTS) && *x >= 0.0 && *y >= 0.0 && *w > 0.0 && *h > 0.0
                };
                Some(area.filter(fits).ok_or("`area` is [x, y, width, height] in points from the top left corner of what `of` names")?)
            }
        };
        if area.is_some() && of.as_deref().is_some_and(|of| of.trim().eq_ignore_ascii_case("all")) {
            return Err("`area` is a part of one picture, and `of: \"all\"` gives several: name one".into());
        }
        let (least, most) = (PICTURE_SIDE.start(), PICTURE_SIDE.end());
        let max_size = match given("max_size") {
            None => None,
            Some(v) => {
                let side = v.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| PICTURE_SIDE.contains(n));
                Some(side.ok_or_else(|| format!("`max_size` is a whole number of pixels from {least} to {most}"))?)
            }
        };
        let wait_ms = match given("wait_ms") {
            None => 0,
            Some(v) => {
                let wait = v.as_u64().filter(|n| *n <= MAX_WAIT);
                wait.ok_or_else(|| format!("`wait_ms` is a whole number of milliseconds up to {MAX_WAIT}"))?
            }
        };
        Ok(Shot { of, area, max_size, wait_ms })
    }
}

/// A request, read.
#[derive(Debug, PartialEq)]
pub enum Request {
    Hello,
    /// The current desktop selection and active view; only a window can answer this.
    Context,
    /// What the desktop's window shows, by name; only it can answer this.
    Windows,
    /// A picture of the desktop's window; only it can answer this.
    Screenshot(Shot),
    /// `read_only`: the agent's side asks to only read, whatever the window lets.
    Execute {
        command: String,
        params: Value,
        read_only: bool,
    },
    /// `dry_run`: tried and taken back ([`Session::script_dry_run`]), what it would do said and nothing of it kept.
    Script {
        text: String,
        atomic: bool,
        dry_run: bool,
        read_only: bool,
    },
    /// The command catalog, with the session's plugin commands.
    Catalog,
    /// Save the current project to a file, or create or open one, the way the MCP tools `save`, `new` and `open` do. `file` is
    /// absolute in a window; `new` and `open` require it, `save` without one writes the session's own file.
    Lifecycle {
        action: Lifecycle,
        file: Option<PathBuf>,
        name: Option<String>,
        overwrite: bool,
        discard_current: bool,
        /// `save`: override the file format's default compression.
        compress: Option<bool>,
        read_only: bool,
    },
}

/// The three file actions of [`Request::Lifecycle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifecycle {
    Save,
    New,
    Open,
}

/// Why a request line was not taken.
#[derive(Debug, PartialEq)]
pub enum Error {
    /// The token is missing or wrong: the connection is dropped.
    Token,
    /// The line is no request: what is wrong with it.
    Request(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Token => f.write_str("the token is missing or wrong: the window's bridge file has it"),
            Error::Request(why) => f.write_str(why),
        }
    }
}

/// Whether two tokens are the same, in a time that does not say how much of one was right.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// Reads a request line, for a window whose token is `token`.
pub fn parse(line: &str, token: &str) -> Result<Request, Error> {
    let bad = |why: &str| Error::Request(why.to_string());
    let request: Value = serde_json::from_str(line).map_err(|e| Error::Request(format!("not JSON: {e}")))?;
    let Some(o) = request.as_object() else { return Err(bad("a request is an object")) };
    if !o.get("token").and_then(Value::as_str).is_some_and(|t| same(t, token)) {
        return Err(Error::Token);
    }
    let read_only = match o.get("read_only") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(bad("`read_only` is true or false")),
    };
    match o.get("op").and_then(Value::as_str) {
        Some("hello") => Ok(Request::Hello),
        Some("context") => Ok(Request::Context),
        Some("windows") => Ok(Request::Windows),
        Some("screenshot") => Shot::read(o).map(Request::Screenshot).map_err(Error::Request),
        Some("execute") => {
            let command = o.get("command").and_then(Value::as_str).ok_or_else(|| bad("`execute` needs a `command`, a string"))?;
            let params = match o.get("params") {
                None | Some(Value::Null) => json!({}),
                Some(p @ Value::Object(_)) => p.clone(),
                Some(_) => return Err(bad("`params` is an object")),
            };
            Ok(Request::Execute { command: command.to_string(), params, read_only })
        }
        Some("catalog") => Ok(Request::Catalog),
        Some("script") => {
            let text = o.get("text").and_then(Value::as_str).ok_or_else(|| bad("`script` needs `text`, a string"))?;
            let atomic = match o.get("atomic") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err(bad("`atomic` is true or false")),
            };
            let dry_run = match o.get("dry_run") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err(bad("`dry_run` is true or false")),
            };
            Ok(Request::Script { text: text.to_string(), atomic, dry_run, read_only })
        }
        Some("lifecycle") => {
            let action = match o.get("action").and_then(Value::as_str) {
                Some("save") => Lifecycle::Save,
                Some("new") => Lifecycle::New,
                Some("open") => Lifecycle::Open,
                Some(other) => return Err(bad(&format!("unknown lifecycle action `{other}`: save, new or open"))),
                None => return Err(bad("`lifecycle` needs an `action`, save, new or open")),
            };
            let file = match o.get("file") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) if s.is_empty() => return Err(bad("`file` is a path, not empty")),
                Some(Value::String(s)) => {
                    let path = PathBuf::from(s);
                    if !path.is_absolute() {
                        return Err(bad("`file` is an absolute path"));
                    }
                    Some(path)
                }
                Some(_) => return Err(bad("`file` is a path")),
            };
            if matches!(action, Lifecycle::New | Lifecycle::Open) && file.is_none() {
                return Err(bad("`new` and `open` need a `file`, a path"));
            }
            let name = match o.get("name") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) if s.chars().count() <= 1024 => Some(s.clone()),
                Some(_) => return Err(bad("`name` is text of at most 1024 characters")),
            };
            let flag = |key: &str| match o.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::Bool(b)) => Ok(Some(*b)),
                Some(_) => Err(bad(&format!("`{key}` is true or false"))),
            };
            let overwrite = flag("overwrite")?.unwrap_or(false);
            let discard_current = flag("discard_current")?.unwrap_or(false);
            let compress = flag("compress")?;
            Ok(Request::Lifecycle { action, file, name, overwrite, discard_current, compress, read_only })
        }
        Some(other) => {
            Err(Error::Request(format!("unknown op `{other}`: hello, execute, script, lifecycle, catalog, context, windows or screenshot")))
        }
        None => Err(bad("a request has an `op`")),
    }
}

/// Refuses a command that would replace the project, its id in any case.
fn refuse(command: &str) -> Result<(), String> {
    match find(command) {
        Some(c) if REFUSED.contains(&c.id) => Err(format!(
            "`{}` would replace the project the window has open, which is the user's: an agent never starts, opens or recovers \
             a project in a window; the user does, with File > New and File > Open",
            c.id
        )),
        _ => Ok(()),
    }
}

/// Runs a request on `session`, as `access` lets the window's agents: read-only ([`Session::reading`]) when the window lets
/// them only read or the request asks to. A script is read through before it runs, so a line that would replace the project
/// stops it before any line has.
pub fn run(session: &mut Session, request: &Request, access: Access) -> Result<Value, String> {
    let how = match (access, request) {
        (Access::Read, _) => Some(LET_EDIT),
        (
            _,
            Request::Execute { read_only: true, .. } | Request::Script { read_only: true, .. } | Request::Lifecycle { read_only: true, .. },
        ) => Some(ASKED),
        _ => None,
    };
    match how {
        Some(how) => session.reading(how, |s| answer(s, request, access)),
        None => answer(session, request, access),
    }
}

fn answer(session: &mut Session, request: &Request, access: Access) -> Result<Value, String> {
    match request {
        Request::Context => Err(NO_CONTEXT.into()),
        Request::Windows | Request::Screenshot(_) => Err(NO_PICTURES.into()),
        Request::Hello => Ok(json!({
            "app": "openarchistudio",
            "version": env!("CARGO_PKG_VERSION"),
            "project": session.model.name,
            "read_only": access == Access::Read,
        })),
        Request::Execute { command, params, .. } => {
            refuse(command)?;
            session.execute(command, params)
        }
        Request::Catalog => Ok(session.catalog()),
        Request::Lifecycle { action, file, name, overwrite, discard_current, compress, .. } => match action {
            Lifecycle::Save => crate::commands::save_at(session, file.as_deref(), &json!({"compress": compress})),
            Lifecycle::New => {
                let Some(file) = file else { return Err("new: `file` is required".into()) };
                if let Some(how) = session.read_only {
                    return Err(format!("`new` would replace the project, {}: {how}", crate::engine::READ_ONLY));
                }
                crate::commands::new_at(session, file, name.as_deref(), *overwrite, *discard_current, None, Default::default())
            }
            Lifecycle::Open => {
                let Some(file) = file else { return Err("open: `file` is required".into()) };
                if let Some(how) = session.read_only {
                    return Err(format!("`open` would replace the project, {}: {how}", crate::engine::READ_ONLY));
                }
                crate::commands::open_at(session, file, *discard_current, &json!({}))
            }
        },
        Request::Script { text, atomic, dry_run, .. } => {
            for (n, line) in text.lines().enumerate() {
                if let Ok(Some(line)) = crate::engine::script_line(line) {
                    refuse(line.command).map_err(|e| format!("line {}: {e}", n + 1))?;
                }
            }
            if *dry_run {
                return session.script_dry_run(text);
            }
            let results = if *atomic { session.script_atomic(text) } else { session.script(text) }?;
            Ok(json!(results))
        }
    }
}

/// The reply line for a result.
pub fn reply(result: Result<Value, String>) -> String {
    match result {
        Ok(v) => json!({"ok": v}),
        Err(e) => json!({"error": e}),
    }
    .to_string()
}

/// A window's way in, as the file keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub port: u16,
    pub token: String,
}

/// Where the file is: beside the user's favorites.
pub fn entry_path() -> Option<PathBuf> {
    favorites::default_path().map(|p| p.with_file_name(FILE))
}

/// Writes the file for the window listening on `entry.port`, readable by the user alone where the system has such a thing.
pub fn write_entry(path: &Path, entry: &Entry) -> io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(json!({"port": entry.port, "token": entry.token}).to_string().as_bytes())
}

/// Reads the file, if it is there and says a port and a token.
pub fn read_entry(path: &Path) -> Option<Entry> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(4096).read_to_string(&mut text).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    Some(Entry { port: u16::try_from(v["port"].as_u64()?).ok()?, token: v["token"].as_str().filter(|t| !t.is_empty())?.to_string() })
}

/// Removes the file, when it is still the one `entry` wrote: another window's is not this one's to remove.
pub fn remove_entry(path: &Path, entry: &Entry) {
    if read_entry(path).as_ref() == Some(entry) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_the_same_only_when_every_byte_is() {
        assert!(same("abc", "abc") && same("", ""));
        assert!(!same("abc", "abd") && !same("abc", "ab") && !same("ab", "abc") && !same("abc", "ABC"));
    }
}
