//! Optional local PLN conversion. The launcher supplies absolute paths to trusted
//! tools. Never find a script or executable relative to a project being opened.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use bimcraft_core::model::Model;
use bimcraft_core::progress::Progress;

pub fn is_pln(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pln"))
}

fn tools() -> Option<[PathBuf; 3]> {
    let get = |key| std::env::var_os(key).map(PathBuf::from).filter(|p| p.is_absolute() && p.is_file());
    Some([get("BIMCRAFT_PLN_PYTHON")?, get("BIMCRAFT_PLN_READER")?, get("BIMCRAFT_PLN_CLI")?])
}

pub(crate) fn available() -> bool {
    tools().is_some()
}

fn run(mut command: Command, dir: &Path, log: &Path, progress: &Progress) -> Result<(), String> {
    progress.check()?;
    let error = File::create(log).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child =
        command.current_dir(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(error).spawn().map_err(|e| format!("PLN: {e}"))?;
    loop {
        if progress.cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return progress.check();
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if status.success() {
                return Ok(());
            }
            let errors = std::fs::read_to_string(log).unwrap_or_default();
            let reason = errors.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("Conversion failed");
            return Err(format!("PLN: {}", reason.chars().take(500).collect::<String>()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub(crate) fn read(source: &Path, progress: Arc<Progress>) -> Result<(Arc<Model>, Option<String>), String> {
    let [python, reader, cli] = tools().ok_or("PLN: start OpenArchiStudio with the local PLN converter configured")?;
    let path = std::path::absolute(source).map_err(|e| e.to_string())?;
    let temp = tempfile::Builder::new().prefix("bimcraft-pln-").tempdir().map_err(|e| e.to_string())?;
    let out = temp.path().join("project");
    let log = temp.path().join("errors.txt");
    progress.stage("Archicad PLN", 0);
    let mut parse = Command::new(python);
    parse.args(["-E", "-s", "-B", "-X", "utf8"]).arg(reader).arg("--").arg(path).arg(&out);
    run(parse, temp.path(), &log, &progress)?;
    progress.stage("OpenArchiStudio", 0);
    let mut build = Command::new(cli);
    build.args(["run", "--script", "build.txt", "--save", "model.bimc"]);
    run(build, &out, &log, &progress)?;
    progress.check()?;
    // Only the in-memory model leaves the scratch directory. Save will ask
    // for a new project file, never writing to the input or a temporary path.
    let model = bimcraft_core::engine::read_project(&out.join("model.bimc"), Some(Arc::clone(&progress)))?;
    progress.check()?;
    let warning = std::fs::read_to_string(out.join("warnings.txt")).ok().filter(|s| !s.trim().is_empty());
    Ok((model, warning))
}
