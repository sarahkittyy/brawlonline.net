//! `brawlonline://` links and replay files handed to the launcher from outside: on its command
//! line at start, through a second start of it (single_instance.rs), and on macOS as the system's
//! open-url and open-file events. A link waits until the page takes it (`takeBrawlLinks`); a file is
//! played and its stats shown.

use crate::host::Host;
use ppo_common::brawl_link::{find_brawl_link, is_brawl_link, parse_brawl_link, BrawlLink};
use ppo_core::Scope;
use ppo_platform::log::{format_text, Arg};
use serde_json::json;
use std::sync::{Arc, Mutex};
use tauri::AppHandle;

const LOG: Scope = Scope::new("");

/// What a command line asks of the launcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// A `brawlonline://` link (the first on the command line).
    Link(String),
    /// A file to open (it may still be a switch, which `handle_open_file` drops).
    File(String),
}

/// What the launcher's own command line asks at start: a link anywhere on it, else its first
/// argument.
pub fn asked_at_start(argv: &[String]) -> Option<Asked> {
    if let Some(link) = find_brawl_link(argv) {
        return Some(Asked::Link(link.to_string()));
    }
    argv.get(1).filter(|arg| !arg.is_empty()).map(|arg| Asked::File(arg.clone()))
}

/// What a second start's command line asks: a link anywhere on it, else
/// its last item, unless the command line is the program alone.
pub fn asked_by_second_instance(argv: &[String]) -> Option<Asked> {
    if let Some(link) = find_brawl_link(argv) {
        return Some(Asked::Link(link.to_string()));
    }
    let last = argv.last().filter(|arg| !arg.is_empty())?;
    if argv.len() == 1 {
        return None;
    }
    Some(Asked::File(last.clone()))
}

/// Command line parameters are not files.
pub fn is_file_argument(arg: &str) -> bool {
    !arg.starts_with('-')
}

/// A second start's command line as the first one is told it (and logs it), in Chromium's command
/// line order: the program, then every switch, then every other argument (each trimmed), whatever
/// their order was. A switch starts with `--` or `-` (on Windows also `/`); after a lone `--`
/// nothing is a switch. A switch with an empty value (`--a=`) loses its `=`. One switch more comes
/// after the others, `--allow-file-access-from-files` ([`ADDED_SWITCH`]): main.log has always listed
/// a second start's command line with it. (A second start with no argument thus asks for that
/// switch as a file, which `handle_open_file` drops.)
pub fn chromium_argv(args: &[String], windows: bool) -> Vec<String> {
    let Some(program) = args.first() else { return Vec::new() };
    let mut switches = Vec::new();
    let mut others = Vec::new();
    let mut parse_switches = true;
    let prefixes: &[&str] = if windows { &["--", "-", "/"] } else { &["--", "-"] };
    for arg in &args[1..] {
        let arg = arg.trim();
        parse_switches &= arg != "--";
        let prefix = prefixes.iter().find(|prefix| arg.starts_with(**prefix)).filter(|prefix| arg.len() > prefix.len());
        match prefix.filter(|_| parse_switches) {
            Some(_) => switches.push(arg.strip_suffix('=').filter(|name| !name.contains('=')).unwrap_or(arg).to_string()),
            None => others.push(arg.to_string()),
        }
    }
    let mut argv = vec![program.clone()];
    argv.extend(switches);
    argv.push(ADDED_SWITCH.to_string());
    argv.extend(others);
    argv
}

/// The switch every second start's command line is listed with (see [`chromium_argv`]).
const ADDED_SWITCH: &str = "--allow-file-access-from-files";

/// The links that arrived, until the page takes them.
#[derive(Default)]
pub struct PendingLinks(Mutex<Vec<BrawlLink>>);

impl PendingLinks {
    pub fn push(&self, link: BrawlLink) {
        self.0.lock().unwrap().push(link);
    }

    /// Each link is handed out once.
    pub fn take(&self) -> Vec<BrawlLink> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

/// A `brawlonline://` link: queued for the page, the window restored and focused (or opened again
/// on macOS), and the page told if it has loaded.
pub fn handle_brawl_link(app: &AppHandle, host: &Arc<Host>, url: &str) {
    let Some(link) = parse_brawl_link(url) else {
        LOG.warn(format!("Ignoring link {url}"));
        return;
    };
    LOG.info(format!("Link: {url}"));
    host.links.push(link);
    if crate::window::main_window(app).is_some() {
        crate::window::restore_and_focus(app);
    } else {
        // macOS with every window closed: the new window takes the link once it loads.
        crate::window::reopen_main();
    }
    if crate::window::did_finish_load() {
        host.deliver("brawlLink_arrived", &[json!({})]);
    }
}

/// A replay file passed on the command line or through the system's file
/// association.
pub fn handle_open_file(app: &AppHandle, host: &Arc<Host>, url: &str) {
    // Filter out command line parameters and invalid urls
    if !is_file_argument(url) {
        return;
    }
    // These two lines are logged at once (in a second start, before the hand-over returns and the
    // later start logs anything of its own).
    LOG.info("Handling file...");
    LOG.info(url.to_string());
    let (app, host, url) = (app.clone(), host.clone(), url.to_string());
    tauri::async_runtime::spawn(async move {
        if !ppo_common::file_exists::file_exists(&url).await {
            return;
        }
        // When handling a request, focus the window
        if crate::window::main_window(&app).is_some() {
            crate::window::restore_and_focus(&app);
        } else {
            crate::window::reopen_main();
        }
        if let Err(err) = host.open_replay_file(&url).await {
            LOG.error("Handling file encountered error");
            LOG.error(err.as_logged());
        }
    });
}

fn act(app: &AppHandle, host: &Arc<Host>, asked: Option<Asked>) {
    match asked {
        Some(Asked::Link(link)) => handle_brawl_link(app, host, &link),
        Some(Asked::File(file)) => handle_open_file(app, host, &file),
        None => {}
    }
}

/// Once the window is made: what the launcher was started with.
pub fn at_start(app: &AppHandle, host: &Arc<Host>, argv: &[String]) {
    act(app, host, asked_at_start(argv));
}

/// A later start handed its command line over. `argv` is that command line ([`chromium_argv`]).
pub fn second_instance(app: &AppHandle, host: &Arc<Host>, argv: &[String]) {
    LOG.info("Second instance detected...");
    LOG.info(format_text(&[Arg::Json(json!(argv))]));
    act(app, host, asked_by_second_instance(argv));
}

/// macOS: a link the system opens with the launcher.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn open_url(app: &AppHandle, host: &Arc<Host>, url: &str) {
    LOG.info(format!("Received open-url event: {url}"));
    if is_brawl_link(url) {
        handle_brawl_link(app, host, url);
        return;
    }
    handle_open_file(app, host, url);
}

/// macOS: a file opened with the launcher.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn open_file(app: &AppHandle, host: &Arc<Host>, path: &str) {
    LOG.info(format!("Received open-file event: {path}"));
    handle_open_file(app, host, path);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn a_start_takes_a_link_anywhere_else_its_first_argument() {
        let exe = r"C:\Program Files\Brawl Online\Brawl Online.exe";
        assert_eq!(asked_at_start(&argv(&[exe])), None);
        assert_eq!(asked_at_start(&argv(&[exe, r"C:\replays\a.brep"])), Some(Asked::File(r"C:\replays\a.brep".into())));
        // Only the first argument is looked at for a file.
        assert_eq!(asked_at_start(&argv(&[exe, "--flag", r"C:\replays\a.brep"])), Some(Asked::File("--flag".into())));
        assert!(!is_file_argument("--flag"));
        assert!(is_file_argument(r"C:\replays\a.brep"));
        assert_eq!(asked_at_start(&argv(&[exe, ""])), None);
        // A link wins wherever it is, in any letter case.
        assert_eq!(
            asked_at_start(&argv(&[exe, r"C:\replays\a.brep", "BrawlOnline://play"])),
            Some(Asked::Link("BrawlOnline://play".into()))
        );
        assert_eq!(asked_at_start(&argv(&[exe, "brawlonline://room/join?code=BCDF"])), Some(Asked::Link("brawlonline://room/join?code=BCDF".into())));
    }

    #[test]
    fn a_second_start_takes_a_link_anywhere_else_its_last_argument() {
        let exe = "launcher";
        // The program alone asks nothing.
        assert_eq!(asked_by_second_instance(&argv(&[exe])), None);
        assert_eq!(asked_by_second_instance(&argv(&[])), None);
        assert_eq!(asked_by_second_instance(&argv(&[exe, "--a", "/replays/a.brep"])), Some(Asked::File("/replays/a.brep".into())));
        // The last item, even when it is a switch (handleOpenFile then drops it).
        assert_eq!(asked_by_second_instance(&argv(&[exe, "/replays/a.brep", "--a"])), Some(Asked::File("--a".into())));
        assert_eq!(asked_by_second_instance(&argv(&[exe, "x", ""])), None);
        assert_eq!(
            asked_by_second_instance(&argv(&[exe, "brawlonline://watch?stream=0123456789ab", "/replays/a.brep"])),
            Some(Asked::Link("brawlonline://watch?stream=0123456789ab".into()))
        );
    }

    #[test]
    fn a_second_starts_command_line_is_listed_as_chromium_lists_it() {
        let exe = r"C:\l\Brawl Online.exe";
        let own = ADDED_SWITCH;
        assert_eq!(chromium_argv(&argv(&[exe]), true), argv(&[exe, own]));
        // Switches first, then the added one, then the rest, each in its own order.
        assert_eq!(
            chromium_argv(&argv(&[exe, "file one.brep", "--b=2", "second", "-a", "/c"]), true),
            argv(&[exe, "--b=2", "-a", "/c", own, "file one.brep", "second"])
        );
        // "/c" is a switch on Windows only.
        assert_eq!(chromium_argv(&argv(&[exe, "/c", "--b"]), false), argv(&[exe, "--b", own, "/c"]));
        // After "--" nothing is a switch; the "--" stays, among the arguments.
        assert_eq!(chromium_argv(&argv(&[exe, "--a", "--", "--b", "x"]), true), argv(&[exe, "--a", own, "--", "--b", "x"]));
        // Trimmed; a lone prefix is an argument; an empty value loses its "=".
        assert_eq!(chromium_argv(&argv(&[exe, "  x  ", "-", "--k=", "--k=v="]), true), argv(&[exe, "--k", "--k=v=", own, "x", "-"]));
        // A second start's line in main.log for these arguments (recorded reference).
        assert_eq!(
            chromium_argv(&argv(&[exe, "file one.brep", "--zz=1", "C:/", "-a", "--k=", "--", "--b"]), true),
            argv(&[exe, "--zz=1", "-a", "--k", own, "file one.brep", "C:/", "--", "--b"])
        );
        assert_eq!(chromium_argv(&[], true), Vec::<String>::new());
    }

    #[test]
    fn links_wait_until_they_are_taken_once() {
        let pending = PendingLinks::default();
        assert!(pending.take().is_empty());
        pending.push(BrawlLink::Play);
        pending.push(BrawlLink::JoinRoom { code: "BCDF".into() });
        assert_eq!(pending.take(), vec![BrawlLink::Play, BrawlLink::JoinRoom { code: "BCDF".into() }]);
        assert!(pending.take().is_empty());
        // What the page gets (`takeBrawlLinks`, typed in src/main/ipc.ts), keys in a fixed order.
        let links = vec![
            BrawlLink::CreateRoom { ruleset: None, is_private: true },
            BrawlLink::JoinRoom { code: "BCDF".into() },
            BrawlLink::Play,
            BrawlLink::Watch { stream: "0123456789ab".into() },
            BrawlLink::Mod { id: "247084".into() },
        ];
        assert_eq!(
            serde_json::to_string(&json!({ "links": links })).unwrap(),
            r#"{"links":[{"kind":"create-room","ruleset":null,"isPrivate":true},{"kind":"join-room","code":"BCDF"},{"kind":"play"},{"kind":"watch","stream":"0123456789ab"},{"kind":"mod","id":"247084"}]}"#
        );
    }
}
