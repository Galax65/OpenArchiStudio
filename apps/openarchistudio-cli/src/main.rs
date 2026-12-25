//! `openarchistudio-cli`: OpenArchiStudio from the command line. Scripts, conversion, and an MCP server for
//! agents, all through the same commands.

mod mcp;
mod pyaddins;
mod screenshot;
mod window;

use std::io::Write;
use std::process::ExitCode;

use openarchistudio_core::cad::DwgReader;
use openarchistudio_core::engine::Session;
use openarchistudio_core::sample::SAMPLE;
use openarchistudio_plugin::{Level, Plugins};
use openarchistudio_pyaddins::skill;
use serde_json::{Value, json};

const USAGE: &str = "USAGE:
  openarchistudio-cli run [FILE] [--sample | --highrise] [--cmd 'ID {json}']… [--script FILE]… [--save PATH]…
      Open an .arch project, import .ifc or .pln, or start empty. In order, build the sample house, run
      commands and scripts (one `ID {json}` per line), save. --save writes by extension:
      .arch (the project; .tarch a template, which open starts a new project from), .ifc (IFC4), .glb (the 3D view's scene as glTF), .svg or .png (the lowest level's plan).
      Scripts may name a line `@name = ID {json}`; later values use `@name`, `$last`, `$-2` or a field such as `@walls.ids.0`.
      --highrise builds an original 20-storey performance sample (about 10,000 elements).
      Use library_scan and library_import for object libraries, object_place and object_edit for placements.
  openarchistudio-cli info FILE         levels, element counts, types and warnings of a project, Archicad PLN or IFC file
  openarchistudio-cli convert IN OUT    a project or IFC file to .ifc, .glb, .svg, .png or .arch
  openarchistudio-cli commands          every command and its parameters
  openarchistudio-cli central probe FOLDER
                                 test exclusive publication and read visibility in an existing central folder
  openarchistudio-cli mcp [--read-only] [FILE | --connect [PORT]]
                                 an MCP server on stdio, for agents: on a headless project of its own (FILE, opened first, or an
                                 empty one), or with --connect on the project open in a window whose control port is open
                                 (`OpenArchiStudio --control PORT` or File > Settings > Agents; without PORT, the last one). With
                                 --read-only the agent may read the project, never change it or write over its file
  openarchistudio-cli screenshot OUT.png [--of NAME] [--area X,Y,W,H] [--max-size PX] [--wait MS] [--port PORT]
                                 a picture of the window whose control port is open: the main window whole, or --of one of its
                                 parts: `view` (the active one), `dialog` (the one in front), a name --list gives, or `all` for
                                 every window of the app (OUT.png, OUT-2.png, …). --area is a part of that, in points from its
                                 top left corner; --wait lets the window go on first
  openarchistudio-cli screenshot --list [--port PORT]
                                 what the window shows: its bars, palettes, views and dialogs, by name
  openarchistudio-cli skill install [DIR]
                                 the skill agents follow to write PyAddins, for Claude Code (~/.claude/skills) and Codex
                                 (~/.agents/skills), or under DIR; then how to give each the MCP server
  openarchistudio-cli skill             the skill itself
  openarchistudio-cli --version         the release";

fn print(out: &mut impl Write, v: &Value) -> Result<(), String> {
    writeln!(out, "{v}").map_err(|e| format!("stdout: {e}"))
}

fn print_pretty(out: &mut impl Write, v: &Value) -> Result<(), String> {
    writeln!(out, "{}", serde_json::to_string_pretty(v).unwrap_or_default()).map_err(|e| format!("stdout: {e}"))
}

/// What a plugin log line says its level is, for the command line.
fn level_name(level: Level) -> &'static str {
    match level {
        Level::Info => "info",
        Level::Warning => "warning",
        Level::Error => "error",
    }
}

/// Reads the plugin folder into `session`, and says what became of each plugin on stderr: the command line and
/// the MCP server have no plugin window to show it in. A missing folder is quiet.
pub(crate) fn load_plugins(session: &mut Session) -> Plugins {
    let plugins = openarchistudio_plugin::load();
    plugins.register(session);
    for e in plugins.log() {
        eprintln!("openarchistudio: plugin `{}` {}: {}", e.plugin, level_name(e.level), e.text);
    }
    plugins
}

/// Says the log lines added since `seen`, and remembers how many there are.
pub(crate) fn note_plugins(plugins: &Plugins, seen: &mut usize) {
    let entries = plugins.log();
    for e in entries.iter().skip(*seen) {
        eprintln!("openarchistudio: plugin `{}` {}: {}", e.plugin, level_name(e.level), e.text);
    }
    *seen = entries.len();
}

fn cli(args: &[String], out: &mut impl Write) -> Result<(), String> {
    if let [cmd, sub, folder] = args
        && cmd == "central"
        && sub == "probe"
    {
        let leftovers = openarchistudio_core::central::folder::probe(std::path::Path::new(folder))?;
        return print_pretty(out, &json!({"ok": true, "leftovers": leftovers}));
    }
    if let [cmd, rest @ ..] = args
        && cmd == "screenshot"
    {
        return screenshot::run(rest, out, window::Window::connect).map_err(|e| format!("screenshot: {e}"));
    }
    let mut s = Session::new();
    s.dwg = dwg_reader();
    s.object_reader = Some(openarchistudio_objects::read_sources);
    #[cfg(feature = "archicad")]
    {
        s.library_reader = Some(openarchistudio_objects::library_assets);
    }
    #[cfg(feature = "archicad")]
    {
        s.object_sources = Some(openarchistudio_objects::discover);
    }
    dwg_writer(&mut s);
    let plugins = load_plugins(&mut s);
    let mut seen = plugins.log().len();
    match args {
        [cmd, rest @ ..] if cmd == "run" => {
            let mut rest = rest.iter();
            while let Some(arg) = rest.next() {
                let mut value = || rest.next().ok_or_else(|| format!("{arg} needs a value\n\n{USAGE}"));
                let results = match arg.as_str() {
                    "--sample" => s.script(SAMPLE).map(|_| Vec::new())?,
                    "--highrise" => vec![s.execute("highrise", &json!({}))?],
                    "--cmd" => s.script(value()?)?,
                    "--script" => {
                        let path = value()?;
                        s.script(&std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?)?
                    }
                    "--save" => vec![s.execute("save", &json!({ "path": value()? }))?],
                    flag if flag.starts_with("--") => return Err(format!("unknown option `{flag}`\n\n{USAGE}")),
                    file => vec![s.execute("open", &json!({ "path": file }))?],
                };
                for r in results.iter().filter(|r| !r.is_null()) {
                    print(out, r)?;
                }
                note_plugins(&plugins, &mut seen);
            }
            Ok(())
        }
        [cmd, file] if cmd == "info" => {
            s.execute("open", &json!({ "path": file }))?;
            print_pretty(out, &s.execute("inspect", &json!({}))?)
        }
        [cmd, from, to] if cmd == "convert" => {
            s.execute("open", &json!({ "path": from }))?;
            print(out, &s.execute("save", &json!({ "path": to }))?)
        }
        [cmd] if cmd == "commands" => {
            let list = s.catalog();
            note_plugins(&plugins, &mut seen);
            print_pretty(out, &list)
        }
        [cmd] if cmd == "skill" => write!(out, "{}", skill::SKILL).map_err(|e| format!("stdout: {e}")),
        [cmd, sub, dir @ ..] if cmd == "skill" && sub == "install" && dir.len() <= 1 => {
            let home = match dir {
                [d] => std::path::PathBuf::from(d),
                _ => skill::home().ok_or("no home folder: give the folder to install under")?,
            };
            let line = |out: &mut dyn Write, text: String| writeln!(out, "{text}").map_err(|e| format!("stdout: {e}"));
            for (agent, file) in skill::install(&home)? {
                line(out, format!("{agent}: {}", file.display()))?;
            }
            line(
                out,
                "\nGive the agent OpenArchiStudio's tools (--connect: the project open in the window, started with `OpenArchiStudio --control 0`):"
                    .into(),
            )?;
            for c in skill::mcp_commands(&skill::cli_beside()) {
                line(out, format!("  {c}"))?;
            }
            Ok(())
        }
        [flag] if flag == "--version" || flag == "-V" => {
            writeln!(out, "OpenArchiStudio CLI {}", env!("CARGO_PKG_VERSION")).map_err(|e| format!("stdout: {e}"))
        }
        _ => Err(USAGE.into()),
    }
}

/// What follows `mcp`.
#[derive(Debug, Default, PartialEq)]
struct McpArgs {
    /// `--connect`, with a port or without: none inside is a window, whichever the bridge file names.
    connect: Option<Option<u16>>,
    /// `--read-only`: the agent may read the project and never change it.
    read_only: bool,
    /// The project a headless server opens before it answers.
    file: Option<String>,
}

const MCP_USAGE: &str = "usage: openarchistudio-cli mcp [--read-only] [FILE | --connect [PORT]]";

fn mcp_args(args: &[String]) -> Result<McpArgs, String> {
    let mut a = McpArgs::default();
    let mut rest = args.iter().peekable();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--read-only" => a.read_only = true,
            "--connect" if a.connect.is_none() => {
                let port = rest.next_if(|p| !p.starts_with("--"));
                a.connect = Some(port.map(|p| p.parse().map_err(|_| format!("`{p}` is not a port: a number up to 65535"))).transpose()?);
            }
            flag if flag.starts_with('-') => return Err(format!("`{flag}`: {MCP_USAGE}")),
            file if a.file.is_none() => a.file = Some(file.to_string()),
            _ => return Err(MCP_USAGE.into()),
        }
    }
    if a.connect.is_some() && a.file.is_some() {
        return Err(format!("a window has its own project: --connect takes no FILE ({MCP_USAGE})"));
    }
    Ok(a)
}

/// The MCP server `args` asks for: attached to a window, or on a session of its own with its file open, and read-only when asked.
fn mcp_server(args: McpArgs) -> Result<mcp::Server, String> {
    let mut server = match args.connect {
        Some(port) => mcp::Server::attached(window::Window::connect(port)?),
        None => mcp::Server::new(),
    };
    if let Some(file) = &args.file {
        server.open(file)?;
    }
    if args.read_only {
        server.read_only();
    }
    Ok(server)
}

/// The DWG reader a session is given: `openarchistudio-dwg`'s, which reads a drawing in a child process of this program, behind the
/// `dwg` feature. A build without it hands none, and a DWG says to save it as DXF.
#[cfg(feature = "dwg")]
fn dwg_reader() -> Option<DwgReader> {
    openarchistudio_dwg::reader()
}

#[cfg(not(feature = "dwg"))]
fn dwg_reader() -> Option<DwgReader> {
    None
}

/// The DWG writer a session's exports are given: `openarchistudio-dwg`'s, which writes a drawing in a child process of this program,
/// behind the `dwg` feature. A build without it leaves DWG listed as planned.
#[cfg(feature = "dwg")]
pub(crate) fn dwg_writer(session: &mut Session) {
    if let Some(w) = openarchistudio_dwg::writer() {
        session.exports.register(w);
    }
}

#[cfg(not(feature = "dwg"))]
pub(crate) fn dwg_writer(_: &mut Session) {}

/// What this program does when it's started as the child that reads a DWG (`openarchistudio_dwg::CHILD_ARG`): none when it isn't.
#[cfg(feature = "dwg")]
fn dwg_child(args: &[String]) -> Option<ExitCode> {
    openarchistudio_dwg::child_main(args)
}

#[cfg(not(feature = "dwg"))]
fn dwg_child(_: &[String]) -> Option<ExitCode> {
    None
}

/// Counts what this program allocates, so a file being read is held to the memory the machine has free (the core's `memory.rs`).
#[global_allocator]
static ALLOC: cap::Cap<std::alloc::System> = cap::Cap::new(std::alloc::System, usize::MAX);

/// What the core measures a file being read by: what this program has allocated, and what the machine has free (less, where a
/// container holds it to less).
fn meter() -> openarchistudio_core::memory::Meter {
    openarchistudio_core::memory::Meter { used: || ALLOC.allocated(), free: free_memory }
}

fn free_memory() -> Option<u64> {
    let mut s = sysinfo::System::new().ok()?;
    s.refresh_memory();
    let free = s.cgroup_limits().map_or(s.available_memory(), |c| c.free_memory.min(s.available_memory()));
    (free > 0).then_some(free)
}

fn main() -> ExitCode {
    openarchistudio_core::memory::install(meter());
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = dwg_child(&args) {
        return code;
    }
    if args.first().is_some_and(|a| a == "mcp") {
        let mut server = match mcp_args(&args[1..]).and_then(mcp_server) {
            Ok(server) => server,
            Err(e) => {
                eprintln!("openarchistudio-cli mcp: {e}");
                return ExitCode::FAILURE;
            }
        };
        return match server.serve(std::io::stdin().lock(), std::io::stdout().lock()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("openarchistudio-cli mcp: {e}");
                ExitCode::FAILURE
            }
        };
    }
    match cli(&args, &mut std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn cli_out(args: &[&str]) -> Result<String, String> {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut out = Vec::new();
        cli(&args, &mut out).map(|()| String::from_utf8(out).unwrap())
    }

    #[test]
    fn central_probe_reports_staged_files_without_removing_them() {
        let root = tempfile::tempdir().unwrap();
        let staging = root.path().join("tmp");
        std::fs::create_dir(&staging).unwrap();
        let orphan = staging.join("writer-staged");
        std::fs::write(&orphan, b"unfinished publication").unwrap();
        let out: Value = serde_json::from_str(&cli_out(&["central", "probe", root.path().to_str().unwrap()]).unwrap()).unwrap();
        assert_eq!(out, json!({"ok":true,"leftovers":["writer-staged"]}));
        assert!(orphan.is_file());
    }

    #[test]
    fn skill_install_writes_the_skill_for_both_agents_and_says_how_to_connect_them() {
        let home = tempfile::tempdir().unwrap();
        let out = cli_out(&["skill", "install", &home.path().display().to_string()]).unwrap();
        assert!(skill::installed(home.path()), "{out}");
        assert!(out.contains("Claude Code: ") && out.contains("Codex: "), "{out}");
        assert!(out.contains("claude mcp add openarchistudio -- ") && out.contains("codex mcp add openarchistudio -- "), "{out}");
        assert_eq!(cli_out(&["skill"]).unwrap(), skill::SKILL);
        assert!(cli_out(&["skill", "uninstall"]).is_err());
    }

    #[test]
    fn mcp_is_headless_on_a_file_or_none_or_connects_to_a_window_and_may_only_read_either() {
        let args = |text: &str| text.split_whitespace().map(String::from).collect::<Vec<_>>();
        let mcp = |connect, read_only, file: Option<&str>| Ok(McpArgs { connect, read_only, file: file.map(String::from) });
        assert_eq!(mcp_args(&args("")), mcp(None, false, None));
        assert_eq!(mcp_args(&args("--connect")), mcp(Some(None), false, None));
        assert_eq!(mcp_args(&args("--connect 7000")), mcp(Some(Some(7000)), false, None));
        assert_eq!(mcp_args(&args("--read-only house.arch")), mcp(None, true, Some("house.arch")));
        assert_eq!(mcp_args(&args("house.ifc --read-only")), mcp(None, true, Some("house.ifc")));
        assert_eq!(mcp_args(&args("--connect --read-only")), mcp(Some(None), true, None));
        assert_eq!(mcp_args(&args("--read-only --connect 7000")), mcp(Some(Some(7000)), true, None));
        for bad in ["--connect x", "--connect 70000", "--connect 1 2", "--attach", "a.arch b.arch", "--connect 7000 --connect"] {
            assert!(mcp_args(&args(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_read_only_mcp_server_starts_on_the_file_it_is_given_and_a_file_that_is_not_there_stops_it() {
        let dir = std::env::temp_dir().join(format!("openarchistudio-cli-mcp-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("house.arch");
        let mut s = Session::new();
        s.execute("wall", &json!({"points": [[0, 0], [4000, 0]]})).unwrap();
        s.execute("save", &json!({"path": file})).unwrap();
        let given = McpArgs { connect: None, read_only: true, file: Some(file.to_string_lossy().into_owned()) };
        let mut server = mcp_server(given).unwrap();
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "inspect_model", "arguments": {}}});
        let reply: Value = serde_json::from_str(&server.handle_line(&line.to_string()).unwrap()).unwrap();
        assert!(reply["result"]["content"][0]["text"].as_str().unwrap().contains("\"wall\": 1"), "{reply}");
        let missing = McpArgs { connect: None, read_only: true, file: Some(dir.join("gone.arch").to_string_lossy().into_owned()) };
        assert!(mcp_server(missing).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn script_result_references_create_save_and_reopen_a_hosted_door() {
        let base = std::env::temp_dir().join(format!("openarchistudio-cli-script-references-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let script = base.join("references.txt");
        let project = base.join("references.arch");
        std::fs::write(
            &script,
            r#"@walls = wall {"points":[[0,0],[8000,0],[8000,6000]]}
door {"wall":"@walls.ids.1","offset":3000}
modify {"id":"$last","mark":"Entry"}"#,
        )
        .unwrap();
        let out = cli_out(&["run", "--script", &script.to_string_lossy(), "--save", &project.to_string_lossy()]).unwrap();
        let results: Vec<Value> = out.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let host = results[0]["ids"][1].as_u64().unwrap();
        let query = cli_out(&["run", &project.to_string_lossy(), "--cmd", "elements {\"category\":\"doors\"}"]).unwrap();
        let doors: Value = serde_json::from_str(query.lines().last().unwrap()).unwrap();
        assert_eq!(doors["count"], 1);
        assert_eq!(doors["elements"][0]["mark"], "Entry");
        let mut reopened = Session::new();
        reopened.execute("open", &json!({"path":project})).unwrap();
        let guid: openarchistudio_core::model::Guid = serde_json::from_value(doors["elements"][0]["host"].clone()).unwrap();
        assert!(reopened.model.same(guid, host), "the saved door still belongs to the referenced wall");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn run_builds_the_sample_and_saves_each_format() {
        let base = std::env::temp_dir().join(format!("openarchistudio-cli-{}", std::process::id()));
        let path = |ext: &str| base.with_extension(ext).to_string_lossy().into_owned();
        let (project, ifc, png, svg) = (path("arch"), path("ifc"), path("png"), path("svg"));
        let roof = r#"level {"elevation": 3200, "name": "Roof"}"#;
        let out = cli_out(&["run", "--sample", "--cmd", roof, "--save", &project, "--save", &ifc, "--save", &png]).unwrap();
        assert!(out.contains("\"Roof\""), "{out}");
        assert!(std::fs::read(&png).unwrap().starts_with(b"\x89PNG"));
        assert!(std::fs::read_to_string(&ifc).unwrap().contains("IFCWALL("));
        let info: Value = serde_json::from_str(&cli_out(&["info", &project]).unwrap()).unwrap();
        assert_eq!(info["counts"]["room"], 4);
        assert_eq!(info["levels"][2]["name"], "Roof", "levels sort by elevation");
        cli_out(&["convert", &project, &svg]).unwrap();
        assert!(std::fs::read_to_string(&svg).unwrap().starts_with("<svg"));
        for p in [project, ifc, png, svg] {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn highrise_option_builds_the_shareable_performance_fixture() {
        let out = cli_out(&["run", "--highrise", "--cmd", "inspect {}"]).unwrap();
        let reply: Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
        assert_eq!(reply["storeys"], 20);
        assert_eq!(reply["elements"], 9521);
        let info: Value = serde_json::from_str(out.lines().last().unwrap()).unwrap();
        assert_eq!(info["counts"]["level"], 21);
        assert_eq!(info["counts"]["beam"], 2200);
    }

    #[test]
    fn bad_usage_and_failing_commands_are_errors() {
        assert!(cli_out(&[]).unwrap_err().contains("USAGE"));
        assert!(cli_out(&["run", "--frobnicate"]).unwrap_err().contains("--frobnicate"));
        assert!(cli_out(&["run", "--save"]).unwrap_err().contains("needs"));
        assert!(cli_out(&["run", "--cmd", r#"door {"at": [0, 0]}"#]).unwrap_err().contains("no wall"));
        assert!(cli_out(&["commands"]).unwrap().contains("\"wall\""));
    }

    #[test]
    fn version_names_the_release() {
        let line = format!("OpenArchiStudio CLI {}\n", env!("CARGO_PKG_VERSION"));
        assert_eq!(cli_out(&["--version"]).unwrap(), line);
        assert_eq!(cli_out(&["-V"]).unwrap(), line);
        assert!(cli_out(&["--version", "x"]).unwrap_err().contains("USAGE"));
    }
}
