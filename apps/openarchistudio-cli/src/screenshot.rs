//! Pictures of the window an agent or a developer works beside: `screenshot`, on the command line and as the MCP server's
//! `desktop_screenshot`. The window gives the pictures over its control port (`openarchistudio_core::bridge::Shot`); the files
//! are written here, by whoever asked.

use std::io::Write;
use std::path::{Path, PathBuf};

use openarchistudio_core::bridge::Shot;
use serde_json::{Map, Value, json};

use crate::window::Window;

/// What the command line asked for.
#[derive(Debug, PartialEq)]
struct Asked {
    /// The PNG to write, or none to list what the window shows.
    file: Option<PathBuf>,
    shot: Shot,
    port: Option<u16>,
}

fn read(args: &[String]) -> Result<Asked, String> {
    let (mut file, mut list, mut port, mut shot) = (None, false, None, Map::new());
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().ok_or_else(|| format!("{arg} needs a value"));
        let number = |text: &String| text.trim().parse::<u64>().map_err(|_| format!("{arg} is a whole number, not `{text}`"));
        match arg.as_str() {
            "--list" => list = true,
            "--of" => drop(shot.insert("of".into(), json!(value()?))),
            "--area" => {
                let text = value()?;
                let numbers: Result<Vec<f64>, _> = text.split(',').map(|n| n.trim().parse::<f64>()).collect();
                shot.insert("area".into(), json!(numbers.map_err(|_| format!("--area is X,Y,WIDTH,HEIGHT in points, not `{text}`"))?));
            }
            "--max-size" => drop(shot.insert("max_size".into(), json!(number(value()?)?))),
            "--wait" => drop(shot.insert("wait_ms".into(), json!(number(value()?)?))),
            "--port" => port = Some(value()?.parse().map_err(|_| "--port is a port number".to_string())?),
            flag if flag.starts_with("--") => return Err(format!("unknown option `{flag}`")),
            path if file.is_none() => file = Some(PathBuf::from(path)),
            more => return Err(format!("one file at a time: `{more}`")),
        }
    }
    if list == file.is_some() {
        return Err("give the .png to write, or --list to see what can be pictured".into());
    }
    if let Some(file) = &file {
        png(file)?;
    }
    Ok(Asked { file, shot: Shot::read(&shot)?, port })
}

/// A picture goes only into a `.png`, so a mistyped name never writes over something else.
fn png(file: &Path) -> Result<(), String> {
    match file.extension() {
        Some(e) if e.eq_ignore_ascii_case("png") => Ok(()),
        _ => Err(format!("{}: a picture is written to a .png file", file.display())),
    }
}

/// `screenshot`: the pictures written to files, and what each is as a line of JSON.
pub fn run(args: &[String], out: &mut impl Write, connect: impl FnOnce(Option<u16>) -> Result<Window, String>) -> Result<(), String> {
    let asked = read(args)?;
    let mut window = connect(asked.port)?;
    let said = |e| format!("stdout: {e}");
    let Some(file) = asked.file else {
        let list = window.ask(json!({"op": "windows"}))?;
        return writeln!(out, "{}", serde_json::to_string_pretty(&list).unwrap_or_default()).map_err(said);
    };
    for picture in save(&window.ask(asked.shot.request())?, &file)? {
        writeln!(out, "{picture}").map_err(said)?;
    }
    Ok(())
}

/// Writes the pictures of a reply: the first to `file`, the others beside it (`shot-2.png`, `shot-3.png`), and says of each what
/// it is and where it went.
pub fn save(reply: &Value, file: &Path) -> Result<Vec<Value>, String> {
    png(file)?;
    let mut written = Vec::new();
    for (i, picture) in pictures(reply)?.iter().enumerate() {
        let bytes = picture["pngBase64"].as_str().and_then(openarchistudio_core::texture::unbase64);
        let bytes = bytes.ok_or("the window's picture can't be read")?;
        let path = match i {
            0 => file.to_path_buf(),
            _ => file.with_file_name(format!("{}-{}.png", file.file_stem().unwrap_or_default().to_string_lossy(), i + 1)),
        };
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut about = picture.clone();
        if let Some(o) = about.as_object_mut() {
            o.remove("pngBase64");
            o.insert("path".into(), json!(path));
        }
        written.push(about);
    }
    Ok(written)
}

/// The pictures of a reply, one at least.
pub fn pictures(reply: &Value) -> Result<&Vec<Value>, String> {
    reply["pictures"].as_array().filter(|p| !p.is_empty()).ok_or_else(|| "the window gave no picture".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::tests::stand_in_answering;
    use openarchistudio_core::bridge::Request;

    fn args(line: &str) -> Vec<String> {
        line.split(' ').map(str::to_string).collect()
    }

    /// A window showing two things, each a picture whose bytes are its name.
    fn window() -> Window {
        let entry = stand_in_answering(|request| match request {
            Request::Windows => Some(Ok(json!({"windows": 2, "parts": [{"name": "window"}, {"name": "Settings"}]}))),
            Request::Screenshot(shot) if shot.of.as_deref() == Some("gone") => Some(Err("nothing on the screen is called `gone`".into())),
            Request::Screenshot(shot) => {
                let names = if shot.of.as_deref() == Some("all") { vec!["window", "Settings"] } else { vec!["window"] };
                let picture = |n: &&str| {
                    let bytes = format!("{n} {:?} {:?} {}", shot.area, shot.max_size, shot.wait_ms);
                    json!({"name": n, "width": 2, "height": 1, "pngBase64": openarchistudio_core::texture::base64(bytes.as_bytes())})
                };
                Some(Ok(json!({"pictures": names.iter().map(picture).collect::<Vec<_>>()})))
            }
            _ => None,
        });
        Window::connect_to(&entry).unwrap()
    }

    #[test]
    fn what_the_command_line_asks_for_is_read_and_a_mistake_is_said() {
        let asked = read(&args("shot.png --of Properties --area 0,10,200,100.5 --max-size 800 --wait 250 --port 4000")).unwrap();
        let shot = Shot { of: Some("Properties".into()), area: Some([0.0, 10.0, 200.0, 100.5]), max_size: Some(800), wait_ms: 250 };
        assert_eq!(asked, Asked { file: Some("shot.png".into()), shot, port: Some(4000) });
        assert_eq!(read(&args("--list")).unwrap(), Asked { file: None, shot: Shot::default(), port: None });
        for (line, says) in [
            ("", ".png"),
            ("shot.jpg", ".png"),
            ("shot", ".png"),
            ("shot.png --list", "--list"),
            ("shot.png more.png", "one file"),
            ("shot.png --of", "needs a value"),
            ("shot.png --area 1,2,three,4", "--area"),
            ("shot.png --area 1,2,3", "`area`"),
            ("shot.png --max-size big", "--max-size"),
            ("shot.png --max-size 1", "`max_size`"),
            ("shot.png --wait 999999", "`wait_ms`"),
            ("shot.png --port 99999", "--port"),
            ("shot.png --quality 5", "unknown option `--quality`"),
        ] {
            let why = read(&args(line)).unwrap_err();
            assert!(why.contains(says), "{line}: {why}");
        }
    }

    #[test]
    fn pictures_are_written_where_they_were_asked_for_and_listed() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("shot.png");
        let shoot = |rest: &str| {
            let mut out = Vec::new();
            let all: Vec<String> = std::iter::once(file.display().to_string()).chain(args(rest)).collect();
            let done = run(&all, &mut out, |_| Ok(window()));
            let lines = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).collect::<Vec<_>>();
            done.map(|()| lines)
        };
        let one = shoot("--area 1,2,3,4 --max-size 100 --wait 5").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "window Some([1.0, 2.0, 3.0, 4.0]) Some(100) 5");
        assert_eq!(one, [json!({"name": "window", "width": 2, "height": 1, "path": file})]);
        let all = shoot("--of all").unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1]["path"], json!(folder.path().join("shot-2.png")));
        assert!(std::fs::read_to_string(folder.path().join("shot-2.png")).unwrap().starts_with("Settings"));
        assert!(shoot("--of gone").unwrap_err().contains("`gone`"));
        let mut out = Vec::new();
        run(&args("--list --port 7"), &mut out, |port| {
            assert_eq!(port, Some(7));
            Ok(window())
        })
        .unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&out).unwrap()["parts"][1]["name"], "Settings");
    }
}
