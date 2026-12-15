//! The install step: `NsisUpdater.doInstall` (Windows), `AppImageUpdater.doInstall` with
//! appimage_name.ts's `keepAppImageName` around it (Linux), and `BaseUpdater.spawnLog`. macOS's
//! step is Squirrel.Mac's and is not here (PORT_NOTES.md, "The install step").

use super::rules::CodedError;
use ppo_common::node_error::NodeError;

/// How the engine starts and changes things for an install: the real system, or a test's record.
pub trait InstallOps: Send + Sync {
    /// `spawn(cmd, args, { detached: true, stdio: "ignore", env })` (env None: the process's own).
    /// The error is Node's (`spawn <cmd> <code>`).
    fn spawn_detached(&self, cmd: &str, args: &[String], env: Option<Vec<(String, String)>>) -> Result<(), CodedError>;
    /// `fs.unlinkSync(path)`.
    fn unlink_sync(&self, path: &str) -> Result<(), CodedError>;
    /// `fs.renameSync(from, to)`.
    fn rename_sync(&self, from: &str, to: &str) -> Result<(), CodedError>;
    /// `child_process.execFileSync(cmd, args, { env })`.
    fn exec_file_sync(&self, cmd: &str, args: &[String], env: Option<Vec<(String, String)>>) -> Result<(), CodedError>;
    /// `shell.openPath(path)` (its answer is not looked at).
    fn open_path(&self, path: &str);
    /// `process.env`.
    fn env(&self) -> Vec<(String, String)>;
}

/// What the install step tells the engine (its logger, its "error" and other events).
pub struct InstallEvents<'a> {
    pub info: &'a (dyn Fn(&str) + Send + Sync),
    pub warn: &'a (dyn Fn(&str) + Send + Sync),
    /// `dispatchError(e)`.
    pub error: &'a (dyn Fn(&CodedError) + Send + Sync),
    /// "appimage-filename-updated".
    pub appimage_filename_updated: &'a (dyn Fn(&str) + Send + Sync),
}

/// `BaseUpdater.spawnLog(cmd, args, env)`: the line, then the detached start.
pub fn spawn_log(ops: &dyn InstallOps, events: &InstallEvents, cmd: &str, args: &[String], env: Option<Vec<(String, String)>>) -> Result<(), CodedError> {
    (events.info)(&format!("Executing: {cmd} with args: {}", args.join(",")));
    ops.spawn_detached(cmd, args, env)
}

/// The installer's arguments (`NsisUpdater.doInstall`).
pub fn nsis_args(is_silent: bool, is_force_run_after: bool, package_file: Option<&str>) -> Vec<String> {
    let mut args = vec!["--updated".to_string()];
    if is_silent {
        args.push("/S".into());
    }
    if is_force_run_after {
        args.push("--force-run".into());
    }
    if let Some(p) = package_file {
        args.push(format!("--package-file={p}"));
    }
    args
}

/// `NsisUpdater.doInstall(options)`.
pub fn nsis_do_install(
    ops: &dyn InstallOps,
    events: &InstallEvents,
    installer_path: Option<&str>,
    package_file: Option<&str>,
    resources_path: &str,
    is_silent: bool,
    is_force_run_after: bool,
    is_admin_rights_required: bool,
) -> bool {
    let Some(installer) = installer_path else {
        (events.error)(&CodedError::plain("No update filepath provided, can't quit and install"));
        return false;
    };
    let args = nsis_args(is_silent, is_force_run_after, package_file);
    let elevate = ppo_dolphin_base::node_path::join(&[resources_path, "elevate.exe"]);
    let call_using_elevation = || {
        let mut elevated = vec![installer.to_string()];
        elevated.extend(args.iter().cloned());
        if let Err(e) = spawn_log(ops, events, &elevate, &elevated, None) {
            (events.error)(&e);
        }
    };
    if is_admin_rights_required {
        (events.info)("isAdminRightsRequired is set to true, run installer using elevate.exe");
        call_using_elevation();
        return true;
    }
    if let Err(e) = spawn_log(ops, events, installer, &args, None) {
        let code = e.code.clone().unwrap_or_else(|| "undefined".into());
        (events.info)(&format!(
            "Cannot run installer: error code: {code}, error message: \"{}\", will be executed again using elevate if EACCES, and will try to use electron.shell.openItem if ENOENT",
            e.message
        ));
        match code.as_str() {
            "UNKNOWN" | "EACCES" => call_using_elevation(),
            "ENOENT" => ops.open_path(installer),
            _ => (events.error)(&e),
        }
    }
    true
}

fn posix_basename(p: &str) -> &str {
    let t = p.trim_end_matches('/');
    t.rsplit('/').next().unwrap_or(t)
}

fn posix_dirname(p: &str) -> String {
    match p.trim_end_matches('/').rfind('/') {
        Some(0) => "/".into(),
        Some(i) => p[..i].to_string(),
        None => ".".into(),
    }
}

fn posix_join(a: &str, b: &str) -> String {
    if a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

fn has_version(name: &str) -> bool {
    static PATTERN: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    PATTERN.get_or_init(|| regex::Regex::new(r"\d+\.\d+\.\d+").expect("a pattern")).is_match(name)
}

/// Where AppImageUpdater moves the downloaded file: over the running AppImage when the names are
/// the same or the running one's name holds no version, else beside it under the new name.
pub fn appimage_destination(app_image_file: &str, installer_path: &str) -> String {
    let existing = posix_basename(app_image_file);
    if posix_basename(installer_path) == existing || !has_version(existing) {
        app_image_file.to_string()
    } else {
        posix_join(&posix_dirname(app_image_file), posix_basename(installer_path))
    }
}

/// `AppImageUpdater.doInstall(options)`: an Err is what it throws.
pub fn appimage_do_install(ops: &dyn InstallOps, events: &InstallEvents, installer_path: Option<&str>, is_force_run_after: bool) -> Result<bool, CodedError> {
    let env = ops.env();
    let Some(app_image) = env.iter().find(|(k, _)| k == "APPIMAGE").map(|(_, v)| v.clone()) else {
        return Err(CodedError::new("APPIMAGE env is not defined", "ERR_UPDATER_OLD_FILE_NOT_FOUND"));
    };
    if !app_image.starts_with('/') || app_image.contains('\0') {
        return Err(CodedError::new(format!("APPIMAGE env is not a valid absolute path: \"{app_image}\""), "ERR_UPDATER_OLD_FILE_NOT_FOUND"));
    }
    ops.unlink_sync(&app_image)?;
    let Some(installer) = installer_path else {
        (events.error)(&CodedError::plain("No update filepath provided, can't quit and install"));
        return Ok(false);
    };
    let destination = appimage_destination(&app_image, installer);
    ops.exec_file_sync("mv", &["-f".to_string(), installer.to_string(), destination.clone()], None)?;
    if destination != app_image {
        (events.appimage_filename_updated)(&destination);
    }
    let mut child_env = env.clone();
    child_env.push(("APPIMAGE_SILENT_INSTALL".into(), "true".into()));
    if is_force_run_after {
        // (Not awaited: a failed start is an unhandled rejection in the original.)
        let _ = spawn_log(ops, events, &destination, &[], Some(child_env));
    } else {
        child_env.push(("APPIMAGE_EXIT_AFTER_INSTALL".into(), "true".into()));
        ops.exec_file_sync(&destination, &[], Some(child_env))?;
    }
    Ok(true)
}

/// appimage_name.ts's `keepAppImageName` around `install` (the AppImage step): gives the downloaded
/// file the running AppImage's name first, so the update replaces that file in place. `install`
/// gets the installer's path to use.
pub fn keep_appimage_name<T>(
    ops: &dyn InstallOps,
    warn: &dyn Fn(&str),
    installer_path: Option<&str>,
    env: &[(String, String)],
    install: impl FnOnce(Option<&str>) -> T,
) -> T {
    let running = env.iter().find(|(k, _)| k == "APPIMAGE").map(|(_, v)| v.as_str()).filter(|v| !v.is_empty());
    let (Some(running), Some(downloaded)) = (running, installer_path.filter(|d| !d.is_empty())) else {
        return install(installer_path);
    };
    let name = ppo_dolphin_base::node_path::basename(running);
    if ppo_dolphin_base::node_path::basename(downloaded) == name {
        return install(installer_path);
    }
    let renamed = ppo_dolphin_base::node_path::join(&[&ppo_dolphin_base::node_path::dirname(downloaded), &name]);
    if let Err(e) = ops.rename_sync(downloaded, &renamed) {
        warn(&format!("Could not give the update the AppImage's name {name}: {}", e.stack()));
        return install(installer_path);
    }
    warn(&format!("Installing the update as {running}"));
    install(Some(&renamed))
}

/// The system's [`InstallOps`].
pub struct SystemOps;

fn spawn_error(e: &std::io::Error, cmd: &str) -> CodedError {
    let code = match e.raw_os_error() {
        Some(raw) => ppo_common::node_error::code_of_os_error(raw),
        None => ppo_common::node_error::code_of(e),
    };
    CodedError { name: "Error".into(), message: format!("spawn {cmd} {code}"), code: Some(code.to_string()) }
}

/// `child_process.execFileSync(cmd, args, { env })`: spawnSync with three pipes, the child started
/// as libuv starts it (ppo-common's node_spawn: the environment in its order, no input), waited
/// for; its stderr is written on to this process's (execFileSync's default). A start that fails
/// throws spawnSync's error ("spawnSync <cmd> <CODE>"); an exit other than 0, or a signal, throws
/// "Command failed: <cmd> <args>" with the child's stderr after a line end when it wrote any
/// (checkExecSyncError). spawnSync's 1 MiB maxBuffer is not kept: mv and an AppImage's silent
/// install write next to nothing.
pub fn exec_file_sync(cmd: &str, args: &[String], env: Option<Vec<(String, String)>>) -> Result<(), CodedError> {
    use ppo_common::node_spawn::{self, NodeSpawnOptions, NodeStdio};
    use tokio::io::AsyncReadExt;
    let options = NodeSpawnOptions { env: env.map(electron_child_env), stdio: [NodeStdio::Pipe; 3], ..Default::default() };
    let (file, argv) = (cmd.to_owned(), args.to_vec());
    // execFileSync blocks its caller: the child is run on a thread of its own with a runtime of its own.
    let ran = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        runtime.block_on(async move {
            let mut child = node_spawn::spawn(&file, &argv, &options)?;
            drop(child.stdin.take());
            let read = |pipe: Option<ppo_common::node_spawn::NodeChildOutput>| async move {
                let mut bytes = Vec::new();
                if let Some(mut pipe) = pipe {
                    let _ = pipe.read_to_end(&mut bytes).await;
                }
                bytes
            };
            let (_stdout, stderr) = tokio::join!(read(child.stdout.take()), read(child.stderr.take()));
            let exit = child.wait_exit().await?;
            Ok::<_, std::io::Error>((exit, stderr))
        })
    })
    .join()
    .expect("execFileSync's thread");
    let (exit, stderr) = match ran {
        Ok(ran) => ran,
        Err(e) => {
            let code = match e.raw_os_error() {
                Some(raw) => ppo_common::node_error::code_of_os_error(raw),
                None => ppo_common::node_error::code_of(&e),
            };
            return Err(CodedError { name: "Error".into(), message: format!("spawnSync {cmd} {code}"), code: Some(code.to_string()) });
        }
    };
    if !stderr.is_empty() {
        use std::io::Write;
        let _ = std::io::stderr().write_all(&stderr);
    }
    if exit.code == Some(0) {
        return Ok(());
    }
    let mut message = format!("Command failed: {}", std::iter::once(cmd.to_string()).chain(args.iter().cloned()).collect::<Vec<_>>().join(" "));
    let stderr = String::from_utf8_lossy(&stderr);
    if !stderr.is_empty() {
        message.push('\n');
        message.push_str(&stderr);
    }
    Err(CodedError { name: "Error".into(), message, code: None })
}

/// The environment of a child of the Electron launcher: Electron's main process sets
/// ORIGINAL_XDG_CURRENT_DESKTOP (to "undefined" where there is none) in its own environment.
pub fn electron_child_env(mut env: Vec<(String, String)>) -> Vec<(String, String)> {
    if !env.iter().any(|(k, _)| k == "ORIGINAL_XDG_CURRENT_DESKTOP") {
        let value = env.iter().find(|(k, _)| k == "XDG_CURRENT_DESKTOP").map(|(_, v)| v.clone()).unwrap_or_else(|| "undefined".into());
        env.push(("ORIGINAL_XDG_CURRENT_DESKTOP".into(), value));
    }
    env
}

impl InstallOps for SystemOps {
    fn spawn_detached(&self, cmd: &str, args: &[String], env: Option<Vec<(String, String)>>) -> Result<(), CodedError> {
        // spawn(cmd, args, { stdio: "ignore", env, detached: true }) and unref(), as libuv starts it (node_spawn):
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP and out of libuv's job on Windows, setsid() elsewhere.
        use ppo_common::node_spawn::{self, NodeSpawnOptions, NodeStdio};
        let options = NodeSpawnOptions {
            env: Some(electron_child_env(env.unwrap_or_else(|| self.env()))),
            stdio: [NodeStdio::Ignore; 3],
            detached: true,
            ..Default::default()
        };
        match node_spawn::spawn(cmd, args, &options) {
            Ok(_child) => Ok(()),
            Err(e) => {
                let code = ppo_common::node_error::code_of(&e);
                if code.is_empty() || node_spawn::spawn_error_is_emitted(code) {
                    Err(spawn_error(&e, cmd))
                } else {
                    // Thrown from spawn itself (a batch file's EINVAL): `spawn EINVAL`, caught and rejected.
                    Err(CodedError { name: "Error".into(), message: format!("spawn {code}"), code: Some(code.to_string()) })
                }
            }
        }
    }

    fn unlink_sync(&self, path: &str) -> Result<(), CodedError> {
        std::fs::remove_file(path).map_err(|e| NodeError::from_io(&e, "unlink", path).into())
    }

    fn rename_sync(&self, from: &str, to: &str) -> Result<(), CodedError> {
        std::fs::rename(from, to).map_err(|e| NodeError::from_io_dest(&e, "rename", from, to).into())
    }

    fn exec_file_sync(&self, cmd: &str, args: &[String], env: Option<Vec<(String, String)>>) -> Result<(), CodedError> {
        exec_file_sync(cmd, args, env)
    }

    fn open_path(&self, path: &str) {
        #[cfg(windows)]
        let _ = std::process::Command::new("explorer").arg(path).spawn();
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(path).spawn();
        #[cfg(all(unix, not(target_os = "macos")))]
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }

    fn env(&self) -> Vec<(String, String)> {
        // process.env: without Windows' hidden `=C:`-like names.
        ppo_common::node_spawn::process_env()
    }
}

/// execFileSync with stand-ins (shell scripts) for mv and an AppImage.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn exec_file_sync_runs_as_nodes() {
        let dir = std::env::temp_dir().join(format!("ppo-exec-file-sync-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = |name: &str, body: &str| {
            let file = dir.join(name);
            std::fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            file.to_string_lossy().into_owned()
        };
        let seen = dir.join("seen");
        let ok = program("ok", &format!("printf '%s|%s|%s' \"$1\" \"$APPIMAGE_SILENT_INSTALL\" \"$ORIGINAL_XDG_CURRENT_DESKTOP\" > '{}'", seen.display()));
        let env = vec![("PATH".to_string(), "/usr/bin:/bin".to_string()), ("APPIMAGE_SILENT_INSTALL".to_string(), "true".to_string())];
        exec_file_sync(&ok, &["a b".to_string()], Some(env)).unwrap();
        assert_eq!(std::fs::read_to_string(&seen).unwrap(), "a b|true|undefined");
        let failed = program("failed", "echo 'mv: cannot move' >&2; exit 1");
        let err = exec_file_sync(&failed, &["-f".to_string(), "x".to_string()], None).unwrap_err();
        assert_eq!(err.message, format!("Command failed: {failed} -f x\nmv: cannot move\n"));
        assert_eq!(err.code, None);
        // No arguments: no space after the program; no stderr: no line end.
        let quiet = program("quiet", "exit 2");
        assert_eq!(exec_file_sync(&quiet, &[], None).unwrap_err().message, format!("Command failed: {quiet}"));
        let killed = program("killed", "kill -9 $$");
        assert_eq!(exec_file_sync(&killed, &[], None).unwrap_err().message, format!("Command failed: {killed}"));
        let missing = dir.join("missing").to_string_lossy().into_owned();
        let err = exec_file_sync(&missing, &[], None).unwrap_err();
        assert_eq!((err.message, err.code), (format!("spawnSync {missing} ENOENT"), Some("ENOENT".to_string())));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
