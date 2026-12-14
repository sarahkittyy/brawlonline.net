//! launcher/src/dolphin/instance.ts: a Dolphin (or EmissaryRecomp) process the launcher started,
//! and the playback Dolphin's files beside it (its comm file, status, chat, spectators, overlay).
//!
//! The original is an `EventEmitter` with two events, `close` (exit code, signal) and `error`.
//! Here the listeners are [`DolphinInstance::on_close`] / [`DolphinInstance::once_close`] /
//! [`DolphinInstance::on_error`]; they are called in the order they were added, each as an async
//! function of JavaScript is: it runs at once up to its first wait, and the rest goes on by itself
//! (see [`start_now`]). No lock of the instance is held while a listener runs.

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::node_error::code_of;
use ppo_common::node_path;
use ppo_core::{Platform, Scope};
use ppo_dolphin_base::app_image_env::app_image_env::{process_env, sanitize_app_image_env, Env};
use ppo_dolphin_base::spawn_refused::{spawn_refused_error, SpawnFailure};
use ppo_dolphin_base::types::ReplayPlaybackStatus;
use ppo_dolphin_install::InstallError;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::task::Context;
use std::time::Duration;
use tokio::io::AsyncReadExt;

const LOG: Scope = Scope::new("dolphin/instance");

/// The text of `MacOsRosettaRequiredError`.
pub const ROSETTA_REQUIRED_MESSAGE: &str =
    "Rosetta is required to run this executable. Open the Terminal app and run \"softwareupdate --install-rosetta\".";

/// What `start` rejects with: `MacOsRosettaRequiredError`, or the spawn's error (Node's, or
/// spawn_refused.ts's text for a refusal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartError {
    RosettaRequired,
    Failed(InstallError),
}

impl StartError {
    pub fn message(&self) -> &str {
        match self {
            StartError::RosettaRequired => ROSETTA_REQUIRED_MESSAGE,
            StartError::Failed(err) => &err.message,
        }
    }

    pub fn is_rosetta_required(&self) -> bool {
        matches!(self, StartError::RosettaRequired)
    }
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl From<StartError> for InstallError {
    fn from(err: StartError) -> Self {
        match err {
            StartError::RosettaRequired => InstallError::new(ROSETTA_REQUIRED_MESSAGE),
            StartError::Failed(err) => err,
        }
    }
}

/// Calls an async function as JavaScript does: it runs here and now up to its first wait, and the
/// rest goes on by itself on the runtime (an event listener, a promise nobody awaits).
pub fn start_now(task: impl Future<Output = ()> + Send + 'static) {
    let mut task: BoxFuture<'static, ()> = task.boxed();
    let waker = futures::task::noop_waker();
    if task.as_mut().poll(&mut Context::from_waker(&waker)).is_pending() {
        // (A spawned task is polled again at once, so whatever it waits on gets the real waker.)
        tokio::spawn(task);
    }
}

/// instance.ts `SpawnOptions`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpawnOptions {
    /// Added to the launcher's environment (`Record<string, string>`, in its order).
    pub env: Option<Vec<(String, String)>>,
    pub cwd: Option<String>,
    /// No pipes for its output (EmissaryRecomp keeps its own console.log, and writes a lot).
    pub ignore_output: bool,
}

/// A `close` listener: `(code, signal)`. Its future is started as an async listener is.
pub type CloseListener = Arc<dyn Fn(Option<i64>, Option<String>) -> BoxFuture<'static, ()> + Send + Sync>;
/// An `error` listener.
pub type ErrorListener = Arc<dyn Fn(InstallError) + Send + Sync>;

#[derive(Default)]
struct Listeners {
    next: u64,
    /// (id, once, listener)
    close: Vec<(u64, bool, CloseListener)>,
    error: Vec<ErrorListener>,
}

/// What `stop()` needs of the running process.
struct Running {
    pid: u32,
    #[cfg(windows)]
    handle: isize,
    alive: bool,
}

#[derive(Default)]
struct ProcessState {
    started: bool,
    pid: Option<u32>,
    running: Option<Running>,
    /// `kill()` ended it: Node reports the signal (`SIGTERM`) and no code then.
    killed: bool,
}

struct InstanceInner {
    executable_path: String,
    base_params: Vec<String>,
    spawn_options: SpawnOptions,
    listeners: Mutex<Listeners>,
    process: Mutex<ProcessState>,
}

/// instance.ts `DolphinInstance`. Cheap to clone; every clone is the same instance
/// ([`DolphinInstance::same`] is the original's `===`).
#[derive(Clone)]
pub struct DolphinInstance(Arc<InstanceInner>);

impl DolphinInstance {
    /// `baseParams` always passed first: the User folder (`-u`) and, for Play, the boot target (`-e`).
    /// Unlike Slippi we do not pass `-b`: P+'s launcher DOL hands over to the disc, and batch mode
    /// must not treat that hand-over as the end of emulation.
    pub fn new(exec_path: &str, base_params: Vec<String>, spawn_options: SpawnOptions) -> Self {
        DolphinInstance(Arc::new(InstanceInner {
            executable_path: exec_path.to_owned(),
            base_params,
            spawn_options,
            listeners: Mutex::new(Listeners::default()),
            process: Mutex::new(ProcessState::default()),
        }))
    }

    /// `===`.
    pub fn same(&self, other: &DolphinInstance) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn executable_path(&self) -> &str {
        &self.0.executable_path
    }

    pub fn base_params(&self) -> &[String] {
        &self.0.base_params
    }

    pub fn spawn_options(&self) -> &SpawnOptions {
        &self.0.spawn_options
    }

    /// `on("close", listener)`.
    pub fn on_close(&self, listener: impl Fn(Option<i64>, Option<String>) -> BoxFuture<'static, ()> + Send + Sync + 'static) {
        self.add_close(false, Arc::new(listener));
    }

    /// `once("close", listener)`.
    pub fn once_close(&self, listener: impl Fn(Option<i64>, Option<String>) -> BoxFuture<'static, ()> + Send + Sync + 'static) {
        self.add_close(true, Arc::new(listener));
    }

    fn add_close(&self, once: bool, listener: CloseListener) {
        let mut listeners = self.0.listeners.lock().unwrap();
        let id = listeners.next;
        listeners.next += 1;
        listeners.close.push((id, once, listener));
    }

    /// `on("error", listener)`.
    pub fn on_error(&self, listener: impl Fn(InstallError) + Send + Sync + 'static) {
        self.0.listeners.lock().unwrap().error.push(Arc::new(listener));
    }

    /// `emit("close", code, signal)`: the listeners there are now, in order, once ones taken off.
    fn emit_close(&self, code: Option<i64>, signal: Option<String>) {
        let listeners: Vec<CloseListener> = {
            let mut all = self.0.listeners.lock().unwrap();
            let now: Vec<CloseListener> = all.close.iter().map(|(_, _, l)| l.clone()).collect();
            all.close.retain(|(_, once, _)| !once);
            now
        };
        for listener in listeners {
            start_now(listener(code, signal.clone()));
        }
    }

    fn emit_error(&self, err: InstallError) {
        let listeners: Vec<ErrorListener> = self.0.listeners.lock().unwrap().error.clone();
        for listener in listeners {
            listener(err.clone());
        }
    }

    /// Spawns the Dolphin instance with any additional command line parameters.
    pub async fn start(&self, additional_params: Option<Vec<String>>) -> Result<(), StartError> {
        let mut params = self.0.base_params.clone();
        // Add additional params if necessary
        if let Some(additional) = additional_params {
            params.extend(additional);
        }
        self.start_process(&params).await
    }

    /// The process id, while it runs (and after: Node keeps `child.pid`).
    pub fn pid(&self) -> Option<u32> {
        self.0.process.lock().unwrap().pid
    }

    /// Ends the Dolphin process (a spectated stream's end, docs/design/spectating.md §6.2).
    pub fn stop(&self) {
        let mut state = self.0.process.lock().unwrap();
        let Some(running) = state.running.as_ref().filter(|r| r.alive) else {
            return;
        };
        if kill(running) {
            state.killed = true;
        }
    }

    async fn start_process(&self, params: &[String]) -> Result<(), StartError> {
        let executable_path = self.0.executable_path.clone();
        let opts = &self.0.spawn_options;
        let platform = Platform::current();
        // On macOS, the default process.spawn seems to have odd overhead and causes deadlocks in Dolphin's rendering
        // process - as best I can tell, it's not separating the event loops and just choking immediately.
        //
        // tl;dr: for macOS, pass through execFile and set a massively high buffer for performance reasons. The returned
        // child process is ultimately the same, or close enough for now, and keeps the rest of the codebase intact.
        //
        // A program whose output is ignored (EmissaryRecomp) gets no pipes on macOS either: execFile keeps all of a
        // child's output, and ends the child once it passes maxBuffer (the recomp writes that much in a long session).
        let exec_file = platform == Platform::Mac && !opts.ignore_output;
        let env: Option<Env> = if exec_file {
            opts.env.as_ref().map(|extra| merge_env(process_env(), extra))
        } else {
            Some(merge_env(sanitize_app_image_env(), opts.env.as_deref().unwrap_or(&[])))
        };
        let mut command = tokio::process::Command::new(&executable_path);
        add_args(&mut command, params);
        if let Some(env) = env {
            command.env_clear();
            command.envs(env);
        }
        if let Some(cwd) = &opts.cwd {
            command.current_dir(cwd);
        }
        if opts.ignore_output {
            command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        } else if exec_file {
            command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        } else {
            command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        }
        command.kill_on_drop(false);
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(err) => return Err(self.spawn_failed(&err, &executable_path, platform)),
        };
        let pid = child.id().unwrap_or(0);
        #[cfg(windows)]
        let handle = child.raw_handle().map(|h| h as isize).unwrap_or(0);
        #[cfg(windows)]
        assign_to_global_job(handle);
        {
            let mut state = self.0.process.lock().unwrap();
            state.started = true;
            state.pid = Some(pid);
            state.running = Some(Running {
                pid,
                #[cfg(windows)]
                handle,
                alive: true,
            });
        }

        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let this = self.clone();
        let max_buffer = if exec_file { Some(1000 * 1000 * 100) } else { None };
        tokio::spawn(async move {
            // (Node keeps the child's stdin open until it exits.)
            let _stdin = stdin;
            let out_task = tokio::spawn(drain(stdout, max_buffer, this.clone()));
            let err_task = tokio::spawn(read_stderr(stderr, max_buffer, this.clone()));
            let status = child.wait().await;
            let _ = out_task.await;
            let _ = err_task.await;
            let killed = {
                let mut state = this.0.process.lock().unwrap();
                if let Some(running) = state.running.as_mut() {
                    running.alive = false;
                }
                state.killed
            };
            drop(child);
            match status {
                Ok(status) => {
                    let (code, signal) = exit_of(&status, killed);
                    this.emit_close(code, signal);
                }
                Err(err) => {
                    this.emit_error(InstallError::new(err.to_string()));
                }
            }
        });
        Ok(())
    }

    /// Node's failed spawn: for a run-time error (EACCES, EAGAIN, EMFILE, ENFILE, ENOENT) its "error"
    /// event, which is logged, with `spawn <file> <CODE>`; any other is thrown with `spawn <CODE>`.
    fn spawn_failed(&self, err: &std::io::Error, executable_path: &str, platform: Platform) -> StartError {
        if platform == Platform::Mac && ppo_core::node_arch() == "arm64" && err.raw_os_error() == Some(86) {
            // EBADARCH – bad CPU type in executable
            return StartError::RosettaRequired;
        }
        let code = code_of(err);
        let run_time = matches!(code, "EACCES" | "EAGAIN" | "EMFILE" | "ENFILE" | "ENOENT");
        let message = if run_time { format!("spawn {executable_path} {code}") } else { format!("spawn {code}") };
        let failure = SpawnFailure { code: Some(code.to_owned()), message: message.clone() };
        if run_time {
            LOG.error(format!("Could not start {executable_path}: {message}"));
        }
        StartError::Failed(match spawn_refused_error(&failure, executable_path, platform) {
            Some(refused) => InstallError::new(refused.message),
            None => InstallError::new(message).with_code(code),
        })
    }
}

/// `spawn(exe, args, { cwd, env: { ...process.env, ...extra }, stdio: "ignore", windowsHide: true })` (the game
/// switch snapshot makers): in libuv's global job, its command line quoted as libuv quotes it.
pub(crate) fn spawn_hidden(exe: &str, args: &[String], cwd: &str, extra: &[(String, String)]) -> std::io::Result<tokio::process::Child> {
    let mut command = tokio::process::Command::new(exe);
    add_args(&mut command, args);
    command.env_clear();
    command.envs(merge_env(process_env(), extra));
    command.current_dir(cwd);
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        // windowsHide's CREATE_NO_WINDOW (its SW_HIDE start-up flag is not settable here: PORT_NOTES.md, "Deviations").
        command.creation_flags(0x0800_0000);
    }
    command.kill_on_drop(false);
    let child = command.spawn()?;
    #[cfg(windows)]
    assign_to_global_job(child.raw_handle().map(|h| h as isize).unwrap_or(0));
    Ok(child)
}

/// `os.setPriority(pid, os.constants.priority.PRIORITY_BELOW_NORMAL)` (errors ignored, as the original's catch does).
pub(crate) fn set_below_normal_priority(child: &tokio::process::Child) {
    #[cfg(windows)]
    if let Some(handle) = child.raw_handle() {
        // SAFETY: the child's process handle, open while `child` lives.
        unsafe {
            windows_sys::Win32::System::Threading::SetPriorityClass(handle as _, windows_sys::Win32::System::Threading::BELOW_NORMAL_PRIORITY_CLASS);
        }
    }
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        // SAFETY: setpriority(2) with a pid.
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, pid as libc::id_t, 10);
        }
    }
}

/// Node's `(code, signal)` of a child's exit (`killed`: ended by `child.kill()`).
pub(crate) fn exit_code_and_signal(status: &std::process::ExitStatus, killed: bool) -> (Option<i64>, Option<String>) {
    exit_of(status, killed)
}

/// `{ ...base, ...extra }`: a variable named again keeps its place and takes the new value
/// (Windows: names are compared without case, as Node's env object for the child is built).
fn merge_env(mut base: Env, extra: &[(String, String)]) -> Env {
    for (name, value) in extra {
        match base.iter_mut().find(|(k, _)| k == name) {
            Some(entry) => entry.1 = value.clone(),
            None => base.push((name.clone(), value.clone())),
        }
    }
    base
}

#[cfg(windows)]
fn add_args(command: &mut tokio::process::Command, params: &[String]) {
    // libuv's quoting of each argument (quote_cmd_arg), as Node's spawn writes the command line.
    for param in params {
        command.raw_arg(quote_cmd_arg(param));
    }
}

#[cfg(not(windows))]
fn add_args(command: &mut tokio::process::Command, params: &[String]) {
    command.args(params);
}

/// libuv's `quote_cmd_arg` (src/win/process.c).
pub fn quote_cmd_arg(source: &str) -> String {
    if source.is_empty() {
        // Need double quotation for empty argument
        return "\"\"".to_owned();
    }
    if !source.contains([' ', '\t', '"']) {
        // No quotation needed
        return source.to_owned();
    }
    if !source.contains(['"', '\\']) {
        // No embedded double quotes or backlashes, so I can just wrap quote marks around the whole thing.
        return format!("\"{source}\"");
    }
    // Expected input/output:
    //   input : hello"world
    //   output: "hello\"world"
    //   input : hello""world
    //   output: "hello\"\"world"
    //   input : hello\world
    //   output: hello\world
    //   input : hello\\world
    //   output: hello\\world
    //   input : hello\"world
    //   output: "hello\\\"world"
    //   input : hello\\"world
    //   output: "hello\\\\\"world"
    //   input : hello world\
    //   output: "hello world\\"
    let chars: Vec<char> = source.chars().collect();
    let mut target: Vec<char> = vec!['"'];
    let mut quote_hit = true;
    for &c in chars.iter().rev() {
        target.push(c);
        if quote_hit && c == '\\' {
            target.push('\\');
        } else if c == '"' {
            quote_hit = true;
            target.push('\\');
        } else {
            quote_hit = false;
        }
    }
    target.push('"');
    target.into_iter().rev().collect()
}

/// libuv's global job object: every child not detached is in it, so it ends when the launcher does
/// (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) and a crash of it shows no error box
/// (`JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION`).
#[cfg(windows)]
fn assign_to_global_job(process: isize) {
    use std::sync::OnceLock;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
    };
    static JOB: OnceLock<isize> = OnceLock::new();
    let job = *JOB.get_or_init(|| unsafe {
        // SAFETY: plain Win32 calls with valid arguments; the handle lives as long as the process.
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return 0;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK
            | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK
            | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
            | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        job as isize
    });
    if job != 0 && process != 0 {
        // SAFETY: both handles are valid; a failure (a process already in another job) is ignored, as libuv
        // ignores ERROR_ACCESS_DENIED there.
        unsafe {
            AssignProcessToJobObject(job as _, process as _);
        }
    }
}

/// `child.kill()`: Windows `TerminateProcess(handle, 1)`, elsewhere SIGTERM. True when it was sent.
#[cfg(windows)]
fn kill(running: &Running) -> bool {
    let _ = running.pid;
    // SAFETY: the handle is the child's, still open (the waiting task closes it after `alive` is false).
    unsafe { windows_sys::Win32::System::Threading::TerminateProcess(running.handle as _, 1) != 0 }
}

#[cfg(unix)]
fn kill(running: &Running) -> bool {
    // SAFETY: kill(2) with a pid and a signal number.
    unsafe { libc::kill(running.pid as libc::pid_t, libc::SIGTERM) == 0 }
}

/// Node's `(code, signal)` of an exit. On Windows the code is the process's DWORD (a crash is
/// 3221225477, not negative), and a process ended by `kill()` has no code and `SIGTERM`.
fn exit_of(status: &std::process::ExitStatus, killed: bool) -> (Option<i64>, Option<String>) {
    #[cfg(windows)]
    {
        if killed {
            return (None, Some("SIGTERM".to_owned()));
        }
        (status.code().map(|c| c as u32 as i64), None)
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        let _ = killed;
        match status.signal() {
            Some(signal) => (None, Some(signal_name(signal))),
            None => (status.code().map(i64::from), None),
        }
    }
}

#[cfg(unix)]
fn signal_name(signal: i32) -> String {
    match signal {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        7 => "SIGBUS",
        8 => "SIGFPE",
        9 => "SIGKILL",
        10 => "SIGUSR1",
        11 => "SIGSEGV",
        12 => "SIGUSR2",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        15 => "SIGTERM",
        _ => return format!("SIG{signal}"),
    }
    .to_owned()
}

/// The child's stdout: read and dropped (Node buffers what nobody reads; execFile keeps it, and ends
/// the child once it passes `maxBuffer`).
async fn drain(stdout: Option<tokio::process::ChildStdout>, max_buffer: Option<usize>, instance: DolphinInstance) {
    let Some(mut stdout) = stdout else {
        return;
    };
    let mut buf = [0u8; 8192];
    let mut total = 0usize;
    while let Ok(n) = stdout.read(&mut buf).await {
        if n == 0 {
            break;
        }
        total += n;
        if max_buffer.is_some_and(|max| total > max) {
            instance.stop();
        }
    }
}

/// The child's stderr, logged once nothing more came for half a second (lodash `debounce`, 500 ms).
async fn read_stderr(stderr: Option<tokio::process::ChildStderr>, max_buffer: Option<usize>, instance: DolphinInstance) {
    let Some(mut stderr) = stderr else {
        return;
    };
    let combined = Arc::new(Mutex::new((String::new(), 0u64)));
    let mut buf = [0u8; 8192];
    let mut total = 0usize;
    while let Ok(n) = stderr.read(&mut buf).await {
        if n == 0 {
            break;
        }
        total += n;
        if max_buffer.is_some_and(|max| total > max) {
            instance.stop();
        }
        // `data.toString()`: each chunk decoded by itself.
        let text = String::from_utf8_lossy(&buf[..n]).into_owned();
        let (msg, call) = {
            let mut c = combined.lock().unwrap();
            c.0.push_str(&text);
            c.1 += 1;
            (c.0.clone(), c.1)
        };
        let combined = combined.clone();
        // (The debounced call: only the last one within 500 ms runs, with its argument.)
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let mut c = combined.lock().unwrap();
            if c.1 == call {
                c.0.clear();
                drop(c);
                LOG.error(format!("Received Dolphin stderr message: {msg}"));
            }
        });
    }
}

/// How often the playback Dolphin's status file is read (it writes it every 200 ms at most).
const STATUS_POLL_MS: u64 = 250;

/// A listener of the playback Dolphin's status.
pub type StatusListener = Arc<dyn Fn(ReplayPlaybackStatus) + Send + Sync>;

struct PlaybackState {
    last_write_ms: f64,
    /// The last request (`ReplayCommunication`), as the object it was written from.
    last_options: Option<Map<String, Value>>,
    status_timer: Option<tokio::task::JoinHandle<()>>,
    asked_for: HashSet<String>,
    last_status_text: String,
}

struct PlaybackInner {
    instance: DolphinInstance,
    /// Closed to start again (another Project+ release's card): its CLOSED event says so.
    replaced: Mutex<bool>,
    comm_path: String,
    /// The comm file is in this environment variable, not on the command line (`-i`).
    comm_env: Option<String>,
    state: Mutex<PlaybackState>,
    on_needs_play_anyway: Mutex<Option<StatusListener>>,
    on_status: Mutex<Option<StatusListener>>,
}

/// instance.ts `PlaybackDolphinInstance`. Cheap to clone; every clone is the same instance.
#[derive(Clone)]
pub struct PlaybackDolphinInstance(Arc<PlaybackInner>);

/// [`PlaybackDolphinInstance::downgrade`].
#[derive(Clone)]
pub struct WeakPlaybackDolphinInstance(std::sync::Weak<PlaybackInner>);

impl WeakPlaybackDolphinInstance {
    pub fn upgrade(&self) -> Option<PlaybackDolphinInstance> {
        self.0.upgrade().map(PlaybackDolphinInstance)
    }
}

/// `generateTempCommunicationFile`: `<userData>/temp/playback-comms-<24 hex>.json` (the folder made).
fn generate_temp_communication_file(user_data: &str) -> String {
    let tmp_dir = node_path::join(&[user_data, "temp"]);
    let _ = std::fs::create_dir_all(&tmp_dir);
    let bytes = uuid::Uuid::new_v4().into_bytes();
    let unique_id: String = bytes[..12].iter().map(|b| format!("{b:02x}")).collect();
    node_path::join(&[&tmp_dir, &format!("playback-comms-{unique_id}.json")])
}

/// `Math.random().toString(36).slice(2)`: a request's id.
pub(crate) fn random_command_id() -> String {
    let mut n = uuid::Uuid::new_v4().as_u128();
    let mut out = String::new();
    for _ in 0..11 {
        let digit = (n % 36) as u32;
        n /= 36;
        out.push(std::char::from_digit(digit, 36).unwrap());
    }
    out
}

impl PlaybackDolphinInstance {
    /// `commEnv`: the program reads the comm file's path from this environment variable instead of
    /// `-i <comm file>` (EmissaryRecomp: BRAWL_ONLINE_REPLAY_COMM); the rest of the files are the same.
    /// `user_data`: `app.getPath("userData")`.
    pub fn new(user_data: &str, exec_path: &str, base_params: Vec<String>, opts: SpawnOptions, comm_env: Option<String>) -> Self {
        let comm_path = generate_temp_communication_file(user_data);
        let spawn_options = match &comm_env {
            Some(name) => {
                let mut env = opts.env.clone().unwrap_or_default();
                match env.iter_mut().find(|(k, _)| k == name) {
                    Some(entry) => entry.1 = comm_path.clone(),
                    None => env.push((name.clone(), comm_path.clone())),
                }
                SpawnOptions { env: Some(env), ..opts }
            }
            None => opts,
        };
        let instance = DolphinInstance::new(exec_path, base_params, spawn_options);
        let this = PlaybackDolphinInstance(Arc::new(PlaybackInner {
            instance,
            replaced: Mutex::new(false),
            comm_path,
            comm_env,
            state: Mutex::new(PlaybackState {
                last_write_ms: 0.0,
                last_options: None,
                status_timer: None,
                asked_for: HashSet::new(),
                last_status_text: String::new(),
            }),
            on_needs_play_anyway: Mutex::new(None),
            on_status: Mutex::new(None),
        }));

        // Delete the comm file (and Dolphin's status next to it) once Dolphin is closed
        let weak = Arc::downgrade(&this.0);
        this.0.instance.on_close(move |_, _| {
            let weak = weak.clone();
            async move {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let this = PlaybackDolphinInstance(inner);
                if let Some(timer) = this.0.state.lock().unwrap().status_timer.take() {
                    timer.abort();
                }
                // Its last status first: a clip saved just before it closed (manual_clips.ts) is in it.
                this.read_status().await;
                for file in [
                    this.0.comm_path.clone(),
                    format!("{}.status.json", this.0.comm_path),
                    this.chat_path(),
                    this.list_path(),
                    this.overlay_path(),
                ] {
                    if ppo_common::file_exists::file_exists(&file).await {
                        if let Err(err) = tokio::fs::remove_file(&file).await {
                            LOG.warn(ppo_common::node_error::NodeError::from_io(&err, "unlink", &file).to_string());
                        }
                    }
                }
            }
            .boxed()
        });
        this
    }

    /// The process this instance runs.
    pub fn instance(&self) -> &DolphinInstance {
        &self.0.instance
    }

    /// `===`.
    pub fn same(&self, other: &PlaybackDolphinInstance) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// A reference that does not keep the instance (its own listeners hold one).
    pub fn downgrade(&self) -> WeakPlaybackDolphinInstance {
        WeakPlaybackDolphinInstance(Arc::downgrade(&self.0))
    }

    pub fn comm_path(&self) -> &str {
        &self.0.comm_path
    }

    pub fn replaced(&self) -> bool {
        *self.0.replaced.lock().unwrap()
    }

    pub fn set_replaced(&self, replaced: bool) {
        *self.0.replaced.lock().unwrap() = replaced;
    }

    /// `onNeedsPlayAnyway = listener`: Dolphin refused the current replay because it was recorded with
    /// another version (or its match could not be rebuilt here): the launcher asks the player, and
    /// `playAnyway()` plays it all the same (docs/design/replays.md §6.5).
    pub fn set_on_needs_play_anyway(&self, listener: Option<StatusListener>) {
        *self.0.on_needs_play_anyway.lock().unwrap() = listener;
    }

    /// `onStatus = listener`: every change of Dolphin's status (highlights show their progress from it).
    pub fn set_on_status(&self, listener: Option<StatusListener>) {
        *self.0.on_status.lock().unwrap() = listener;
    }

    pub fn on_close(&self, listener: impl Fn(Option<i64>, Option<String>) -> BoxFuture<'static, ()> + Send + Sync + 'static) {
        self.0.instance.on_close(listener);
    }

    pub fn once_close(&self, listener: impl Fn(Option<i64>, Option<String>) -> BoxFuture<'static, ()> + Send + Sync + 'static) {
        self.0.instance.once_close(listener);
    }

    pub fn on_error(&self, listener: impl Fn(InstallError) + Send + Sync + 'static) {
        self.0.instance.on_error(listener);
    }

    pub fn pid(&self) -> Option<u32> {
        self.0.instance.pid()
    }

    pub fn stop(&self) {
        self.0.instance.stop();
    }

    pub async fn start(&self, additional_params: Option<Vec<String>>) -> Result<(), StartError> {
        self.0.instance.start(additional_params).await
    }

    fn chat_path(&self) -> String {
        format!("{}.chat.json", self.0.comm_path)
    }

    fn list_path(&self) -> String {
        format!("{}.spectators.json", self.0.comm_path)
    }

    fn overlay_path(&self) -> String {
        format!("{}.overlay.json", self.0.comm_path)
    }

    /// The seek bar's launcher side (`<comm>.overlay.json`: its colour, the renders asked for from it), or none (null).
    pub async fn write_overlay(&self, overlay: Option<&Value>) -> Result<(), InstallError> {
        write_json(&self.overlay_path(), overlay).await
    }

    /// The request `commandId` written again with `patch` (the same commandId: Dolphin updates what it can, e.g. the
    /// stars, without playing it again). Nothing when another request (or none) is Dolphin's now. True when written.
    pub async fn update(&self, command_id: &str, patch: Map<String, Value>) -> Result<bool, InstallError> {
        let next = {
            let mut state = self.0.state.lock().unwrap();
            let Some(last) = state.last_options.as_ref() else {
                return Ok(false);
            };
            // (Play anyway asked again as `<id>+anyway`: still the same request.)
            let last_id = match last.get("commandId") {
                Some(Value::String(id)) if !id.is_empty() => id.clone(),
                _ => return Ok(false),
            };
            if last_id != command_id && last_id != format!("{command_id}+anyway") {
                return Ok(false);
            }
            let mut next = last.clone();
            for (key, value) in patch {
                next.insert(key, value);
            }
            next.insert("commandId".to_owned(), Value::String(last_id));
            state.last_options = Some(next.clone());
            next
        };
        self.write_comms_file(&next).await?;
        Ok(true)
    }

    /// Spectator chat for Dolphin's window (`<comm>.chat.json`, Online/SpectatorChat.h), or none (null). Written to
    /// a temporary file renamed over it, so Dolphin never reads half of one.
    pub async fn write_chat(&self, chat: Option<&Value>) -> Result<(), InstallError> {
        write_json(&self.chat_path(), chat).await
    }

    /// The Spectators window's list, as far as it was loaded (`<comm>.spectators.json`), or none (null).
    pub async fn write_spectators(&self, list: Option<&Value>) -> Result<(), InstallError> {
        write_json(&self.list_path(), list).await
    }

    /// Dolphin's status of what it plays (`<comm>.status.json`), or `None` before it wrote one.
    pub async fn read_status(&self) -> Option<ReplayPlaybackStatus> {
        let text = tokio::fs::read(format!("{}.status.json", self.0.comm_path)).await.ok()?;
        let text = String::from_utf8_lossy(&text).into_owned();
        let parsed: Value = ppo_settings::js_json::parse(&text).ok()?.to_plain();
        if !(parsed.is_object() || parsed.is_array()) {
            return None;
        }
        // (Handed on as the object it is, its keys and fields as the file has them: the original's `status as ReplayPlaybackStatus`.)
        let status = ReplayPlaybackStatus::from_raw(parsed).ok()?;
        let changed = {
            let mut state = self.0.state.lock().unwrap();
            if text != state.last_status_text {
                state.last_status_text = text;
                true
            } else {
                false
            }
        };
        if changed {
            let listener = self.0.on_status.lock().unwrap().clone();
            if let Some(listener) = listener {
                listener(status.clone());
            }
        }
        Some(status)
    }

    fn watch_status(&self) {
        let mut state = self.0.state.lock().unwrap();
        if state.status_timer.is_some() {
            return;
        }
        let weak = Arc::downgrade(&self.0);
        state.status_timer = Some(tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(STATUS_POLL_MS));
            interval.tick().await;
            loop {
                interval.tick().await;
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let this = PlaybackDolphinInstance(inner);
                // (setInterval does not wait for the read before the next tick.)
                tokio::spawn(async move {
                    let status = this.read_status().await;
                    let listener = {
                        let mut state = this.0.state.lock().unwrap();
                        let id = match state.last_options.as_ref().and_then(|o| o.get("commandId")) {
                            Some(Value::String(id)) if !id.is_empty() => id.clone(),
                            _ => return,
                        };
                        let Some(status) = status.as_ref() else {
                            return;
                        };
                        if status.command_id.as_deref() != Some(id.as_str())
                            || !status.needs_play_anyway.unwrap_or(false)
                            || state.asked_for.contains(&id)
                        {
                            return;
                        }
                        state.asked_for.insert(id);
                        this.0.on_needs_play_anyway.lock().unwrap().clone()
                    };
                    if let (Some(listener), Some(status)) = (listener, status) {
                        listener(status);
                    }
                });
            }
        }));
    }

    /// Plays the last request again, as one recorded with another version.
    pub async fn play_anyway(&self) -> Result<(), StartError> {
        let last = self.0.state.lock().unwrap().last_options.clone();
        if let Some(mut options) = last {
            // A new request (Dolphin acts on a new commandId) that still starts with the one it replaces.
            let id = match options.get("commandId") {
                Some(Value::String(id)) if !id.is_empty() => Some(format!("{id}+anyway")),
                _ => None,
            };
            match id {
                Some(id) => options.insert("commandId".to_owned(), Value::String(id)),
                // (`commandId: undefined`: play() makes a new one.)
                None => options.insert("commandId".to_owned(), Value::Null),
            };
            options.insert("playAnyway".to_owned(), Value::Bool(true));
            self.play(options).await?;
        }
        Ok(())
    }

    async fn write_comms_file(&self, options: &Map<String, Value>) -> Result<(), InstallError> {
        let text = ppo_dolphin_base::js::json_stringify_value(&Value::Object(options.clone()));
        let mode = options.get("mode").and_then(Value::as_str);
        // Ours reads the whole file every 200 ms and acts on a new commandId (ReplayPlayback.cpp), so
        // highlights (the next row, at once) need no wait.
        if mode == Some("highlights") || mode == Some("render") {
            tokio::fs::write(&self.0.comm_path, text).await.map_err(|err| InstallError::io(&err, "open", &self.0.comm_path))?;
            self.0.state.lock().unwrap().last_write_ms = ppo_common::js::date_now();
            return Ok(());
        }
        // Playback Dolphin can't pick up comms file changes within the same second, so
        // defer writing comms file if it's been less than 1 second since last write.
        //
        // However this will only work if only one invocation comes 'early'.
        // If 2 or more invocations happen within a second after the last,
        // they will all be deferred to approximately the same time.
        // I don't think it's deterministic which one will go first (and therefore succeed).
        let diff = ppo_common::js::date_now() - self.0.state.lock().unwrap().last_write_ms;
        if diff < 1000.0 {
            tokio::time::sleep(ppo_common::js::timeout_duration(1000.0 - diff)).await;
        }
        tokio::fs::write(&self.0.comm_path, text).await.map_err(|err| InstallError::io(&err, "open", &self.0.comm_path))?;
        self.0.state.lock().unwrap().last_write_ms = ppo_common::js::date_now();
        Ok(())
    }

    /// Starts Dolphin with the specified replay communication options (`ReplayCommunication`, as the
    /// object the caller made: its keys are written in its order).
    pub async fn play(&self, mut options: Map<String, Value>) -> Result<(), StartError> {
        // Automatically generate a command id if not provided
        let has_id = matches!(options.get("commandId"), Some(Value::String(id)) if !id.is_empty());
        if !has_id {
            options.insert("commandId".to_owned(), Value::String(random_command_id()));
        }

        self.write_comms_file(&options).await.map_err(StartError::Failed)?;
        self.0.state.lock().unwrap().last_options = Some(options);
        self.watch_status();

        let started = self.0.instance.0.process.lock().unwrap().started;
        if !started {
            // Launch this comms file
            let params = if self.0.comm_env.is_some() { vec![] } else { vec!["-i".to_owned(), self.0.comm_path.clone()] };
            self.start(Some(params)).await?;
        }
        Ok(())
    }
}

/// Writes `data` as JSON to `file` (a temporary file renamed over it), or deletes it for `None`.
async fn write_json(file: &str, data: Option<&Value>) -> Result<(), InstallError> {
    let Some(data) = data else {
        let _ = tokio::fs::remove_file(file).await;
        return Ok(());
    };
    let tmp = format!("{file}.launcher.tmp");
    tokio::fs::write(&tmp, ppo_dolphin_base::js::json_stringify_value(data))
        .await
        .map_err(|err| InstallError::io(&err, "open", &tmp))?;
    // On Windows a rename fails while Dolphin has the file open for reading: try again.
    let mut attempt = 0;
    loop {
        match tokio::fs::rename(&tmp, file).await {
            Ok(()) => return Ok(()),
            Err(err) => {
                if attempt >= 10 {
                    let _ = tokio::fs::remove_file(&tmp).await;
                    return Err(InstallError::io_dest(&err, "rename", &tmp, file));
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
        attempt += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_as_libuv() {
        assert_eq!(quote_cmd_arg(""), "\"\"");
        assert_eq!(quote_cmd_arg("hello"), "hello");
        assert_eq!(quote_cmd_arg("hello world"), "\"hello world\"");
        assert_eq!(quote_cmd_arg("hello\"world"), "\"hello\\\"world\"");
        assert_eq!(quote_cmd_arg("hello\"\"world"), "\"hello\\\"\\\"world\"");
        assert_eq!(quote_cmd_arg("hello\\world"), "hello\\world");
        assert_eq!(quote_cmd_arg("hello\\\\world"), "hello\\\\world");
        assert_eq!(quote_cmd_arg("hello\\\"world"), "\"hello\\\\\\\"world\"");
        assert_eq!(quote_cmd_arg("hello\\\\\"world"), "\"hello\\\\\\\\\\\"world\"");
        assert_eq!(quote_cmd_arg("hello world\\"), "\"hello world\\\\\"");
    }
}
