//! The cases of gpu_driver_events.rs and hang_watch.rs (drawing_info.rs' are beside the code), and
//! the recorded answers of tests/golden/watchers.json.

mod common;

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_main::drawing_info::{describe_display_session, describe_displays, describe_gpu_status, DisplayLike};
use ppo_main::gpu_driver_events::{
    driver_event_lines, driver_event_lines_in, driver_events_query, driver_events_text_with, kernel_gpu_event_lines,
    kernel_gpu_events_text_with, xorg_log_lines, xorg_log_paths, xorg_log_text,
};
use ppo_main::hang_watch::{
    page_stack, watch_blocking_pool, watch_call, watch_child_processes, watch_main_loop, watch_window, watch_window_thread, GoneDetails,
    Log, MainLoopOptions, Now,
    PostToWindowThread, WatchedWindow, WindowThreadOptions,
};
use ppo_main::logs_archive::local_fields;
use ppo_main::node_exec::{exec_file, ExecOptions, ExecOutcome};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// As `wevtutil qe System /f:RenderedXml /rd:true` prints them: newest first, on one line.
const NVLDDMKM_153: &str = concat!(
    "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='nvlddmkm'/>",
    "<EventID Qualifiers='0'>153</EventID><Version>0</Version><Level>2</Level><Task>0</Task><Opcode>0</Opcode>",
    "<TimeCreated SystemTime='2026-11-26T13:25:11.8396241Z'/><Channel>System</Channel><Computer>pc</Computer>",
    "</System><EventData><Data>\\Device\\00000430</Data><Data>Error occurred on GPUID: 100</Data>",
    "<Binary>0000</Binary></EventData><RenderingInfo Culture='en-US'><Level>Error</Level><Opcode>Info</Opcode>",
    "</RenderingInfo></Event>"
);
const DISPLAY_4101: &str = concat!(
    "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Display'/>",
    "<EventID Qualifiers='0'>4101</EventID><Level>3</Level><TimeCreated SystemTime='2026-11-26T13:24:39.6223384Z'/>",
    "</System><EventData><Data>nvlddmkm</Data><Data></Data></EventData><RenderingInfo Culture='en-US'>",
    "<Message>Display driver nvlddmkm stopped responding and has successfully recovered.</Message>",
    "<Level>Warning</Level></RenderingInfo></Event>"
);
const NVLDDMKM_13: &str = concat!(
    "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='nvlddmkm'/>",
    "<EventID Qualifiers='49322'>13</EventID><Level>2</Level><TimeCreated SystemTime='2026-11-26T12:31:19.8446503Z'/>",
    "</System><EventData><Data>\\Device\\00000430</Data><Data>Graphics Exception: ESR 0x407020=0x101480 &amp; 0x0</Data>",
    "</EventData><RenderingInfo Culture='en-US'><Level>Error</Level></RenderingInfo></Event>"
);

/// `format(new Date(iso), "yyyy-MM-dd HH:mm:ss")`.
fn local(iso: &str) -> String {
    let [year, month, day, hours, minutes, seconds] = local_fields(ppo_dolphin_base::js::date_parse(iso));
    format!("{year:04}-{month:02}-{day:02} {hours:02}:{minutes:02}:{seconds:02}")
}

// describe("driverEventLines")

#[test]
fn writes_one_line_per_event_oldest_first_with_the_message_or_else_the_data() {
    assert_eq!(
        driver_event_lines(&format!("{NVLDDMKM_153}{DISPLAY_4101}\r\n{NVLDDMKM_13}\r\n")),
        vec![
            format!(
                "{} nvlddmkm 13 Error: \\Device\\00000430 | Graphics Exception: ESR 0x407020=0x101480 & 0x0",
                local("2026-11-26T12:31:19.8446503Z")
            ),
            format!(
                "{} Display 4101 Warning: Display driver nvlddmkm stopped responding and has successfully recovered.",
                local("2026-11-26T13:24:39.6223384Z")
            ),
            format!("{} nvlddmkm 153 Error: \\Device\\00000430 | Error occurred on GPUID: 100", local("2026-11-26T13:25:11.8396241Z")),
        ]
    );
}

#[test]
fn is_empty_when_there_are_none() {
    assert_eq!(driver_event_lines(""), Vec::<String>::new());
}

// describe("kernelGpuEventLines")

// As `journalctl _TRANSPORT=kernel -o short-iso --no-hostname` prints them, an amdgpu hang among other lines.
const JOURNAL: &[&str] = &[
    "2026-11-30T21:39:50+0200 kernel: amdgpu 0000:04:00.0: amdgpu: SMU is initialized successfully!",
    "2026-11-30T21:39:51+0200 kernel: usb 1-1.4: new full-speed USB device number 5 using xhci_hcd",
    "2026-11-30T21:40:01+0200 kernel: [drm] PSR support 0, DC PSR ver -1, sink PSR ver 0 DPCD caps 0x0 su_y_granularity 0",
    "2026-11-30T21:40:03+0200 kernel: amdgpu 0000:04:00.0: [drm] display mode changed",
    "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: ring gfx_0.0.0 timeout, signaled seq=1, emitted seq=3",
    "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: Process information: process dolphin pid 4321 thread dolphin:cs0 pid 4330",
    "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: GPU reset begin!",
    "2026-11-30T21:40:31+0200 kernel: [drm] VRAM is lost due to GPU reset!",
    "2026-11-30T21:40:31+0200 kernel: amdgpu 0000:04:00.0: amdgpu: GPU reset(2) succeeded!",
    "",
];

#[test]
fn keeps_the_graphics_drivers_hang_reset_and_fault_lines_oldest_first() {
    assert_eq!(
        kernel_gpu_event_lines(&JOURNAL.join("\n")),
        vec![
            "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: ring gfx_0.0.0 timeout, signaled seq=1, emitted seq=3",
            "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: Process information: process dolphin pid 4321 thread dolphin:cs0 pid 4330",
            "2026-11-30T21:40:30+0200 kernel: amdgpu 0000:04:00.0: amdgpu: GPU reset begin!",
            "2026-11-30T21:40:31+0200 kernel: [drm] VRAM is lost due to GPU reset!",
            "2026-11-30T21:40:31+0200 kernel: amdgpu 0000:04:00.0: amdgpu: GPU reset(2) succeeded!",
        ]
    );
}

#[test]
fn keeps_a_page_faults_process_address_and_status_lines_kernel_6_18_bug_report_463() {
    let fault = [
        "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: [gfxhub] page fault (src_id:0 ring:24 vmid:3 pasid:558)",
        "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu:  Process project-plus-do pid 4321 thread project-p:cs0 pid 4330",
        "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu:   in page starting at address 0x0000800102345000 from client 0x1b (UTCL2)",
        "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: GCVM_L2_PROTECTION_FAULT_STATUS:0x00301430",
        "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: \t Faulty UTCL2 client ID: SQC (data) (0xa)",
        "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: \t MORE_FAULTS: 0x0",
        "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: \t WALKER_ERROR: 0x0",
        "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: \t PERMISSION_FAULTS: 0x3",
        "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: \t MAPPING_ERROR: 0x0",
        "2026-12-04T00:39:54+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: \t RW: 0x0",
    ];
    let mut journal = vec!["2026-12-04T00:39:50+02:00 kernel: amdgpu 0000:04:00.0: amdgpu: SMU is initialized successfully!"];
    journal.extend(fault);
    assert_eq!(kernel_gpu_event_lines(&journal.join("\n")), fault);
}

#[test]
fn keeps_nvidias_modeset_lines_bug_report_960() {
    let line = "2026-12-21T22:53:24-0500 kernel: nvidia-modeset: ERROR: GPU:0: Failed to query display engine channel state";
    let other = "2026-12-21T22:53:20-0500 kernel: nvidia-modeset: Loading NVIDIA Kernel Mode Setting Driver";
    assert_eq!(kernel_gpu_event_lines(&format!("{other}\n{line}\n")), [line]);
}

#[test]
fn the_x_servers_log_keeps_errors_warnings_and_nvidias_lines_bug_report_960() {
    let log = "[     5.100] (II) LoadModule: \"glx\"\n[     5.200] (II) NVIDIA(0): Setting mode \"DP-2: 2560x1440_120\"\n\
               [    90.000] (EE) NVIDIA(GPU-0): WAIT (2, 8, 0x8000, 0x00001f00, 0x00002a30)\n[    91.000] (WW) a warning\n";
    let kept: Vec<&str> = log.lines().skip(1).collect();
    assert_eq!(xorg_log_lines(log), kept);
    let many = "[ 1.0] (EE) x\n".repeat(250);
    assert_eq!(xorg_log_lines(&many).len(), 200);

    assert_eq!(xorg_log_paths("/home/a", ":1.0"), ["/home/a/.local/share/xorg/Xorg.1.log", "/var/log/Xorg.1.log"]);
    assert_eq!(xorg_log_paths("/home/a", ""), ["/home/a/.local/share/xorg/Xorg.0.log", "/var/log/Xorg.0.log"]);

    let path = std::env::temp_dir().join(format!("ppo-xorg-{}.log", std::process::id())).to_string_lossy().into_owned();
    let missing = format!("{path}.none");
    std::fs::write(&path, log).unwrap();
    let text = xorg_log_text(&[missing.clone(), path.clone()], Some("95.50 700.00\n"));
    std::fs::remove_file(&path).unwrap();
    let text = text.unwrap();
    assert!(text.contains(&path) && text.contains("now 95.50."), "{text}");
    assert!(text.ends_with(&format!("\n\n{}\n", kept.join("\n"))), "{text}");
    assert_eq!(xorg_log_text(&[missing], None), None);
}

#[test]
fn keeps_the_newest_200() {
    let many = (0..250).map(|i| format!("t{i} kernel: amdgpu: GPU reset begin!")).collect::<Vec<_>>().join("\n");
    let lines = kernel_gpu_event_lines(&many);
    assert_eq!(lines.len(), 200);
    assert_eq!(lines[0], "t50 kernel: amdgpu: GPU reset begin!");
}

// describe("driverEventsQuery")

#[test]
fn asks_for_the_display_drivers_sources_in_the_last_14_days() {
    let query = driver_events_query();
    assert!(query.contains("@Name='nvlddmkm' or "));
    assert!(query.contains("@Name='Display'"));
    assert!(query.contains("timediff(@SystemTime) <= 1209600000"));
}

// hang_watch.rs

#[derive(Clone)]
enum Frame {
    /// No `mainFrame`, or no `collectJavaScriptCallStack` on it.
    None,
    Resolve(Option<String>),
    Reject,
    Never,
    Slow(String, u64),
}

struct FakeWindow {
    state: Mutex<(bool, bool, bool)>,
    frame: Mutex<Frame>,
}

impl FakeWindow {
    fn new(frame: Frame, visible: bool, minimized: bool, focused: bool) -> Arc<Self> {
        Arc::new(Self { state: Mutex::new((visible, minimized, focused)), frame: Mutex::new(frame) })
    }
}

impl WatchedWindow for FakeWindow {
    fn is_visible(&self) -> bool {
        self.state.lock().unwrap().0
    }
    fn is_minimized(&self) -> bool {
        self.state.lock().unwrap().1
    }
    fn is_focused(&self) -> bool {
        self.state.lock().unwrap().2
    }
    fn collect_javascript_call_stack(&self) -> Option<BoxFuture<'static, Result<Option<String>, ()>>> {
        Some(match self.frame.lock().unwrap().clone() {
            Frame::None => return None,
            Frame::Resolve(text) => async move { Ok(text) }.boxed(),
            Frame::Reject => async { Err(()) }.boxed(),
            Frame::Never => futures::future::pending().boxed(),
            Frame::Slow(text, after_ms) => async move {
                tokio::time::sleep(Duration::from_millis(after_ms)).await;
                Ok(Some(text))
            }
            .boxed(),
        })
    }
}

fn collector() -> (Log, Arc<Mutex<Vec<String>>>) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = lines.clone();
    (Arc::new(move |line: &str| sink.lock().unwrap().push(line.to_string())), lines)
}

fn clock(start: f64) -> (Now, Arc<Mutex<f64>>) {
    let now = Arc::new(Mutex::new(start));
    let read = now.clone();
    (Arc::new(move || *read.lock().unwrap()), now)
}

/// `await flush()`: what was started runs as far as it can.
async fn flush() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

fn gone(reason: &str, exit_code: f64) -> GoneDetails {
    GoneDetails { reason: reason.to_string(), exit_code, process_type: None, name: None }
}

// describe("watchWindow")

#[tokio::test(start_paused = true)]
async fn logs_the_page_freezing_with_its_stack_and_how_long_until_it_answers_again() {
    let win = FakeWindow::new(
        Frame::Resolve(Some("Error\n    at loop (app://launcher/renderer.js:1:200)\n    at x".to_string())),
        true,
        false,
        true,
    );
    let (log, lines) = collector();
    let (now, time) = clock(1000.0);
    let watch = watch_window(win, log, now, ppo_main::hang_watch::STACK_WAIT_MS);
    watch.unresponsive();
    watch.unresponsive();
    flush().await;
    *time.lock().unwrap() += 42_500.0;
    watch.responsive();
    watch.responsive();
    assert_eq!(
        *lines.lock().unwrap(),
        vec![
            "The launcher's page stopped responding (window shown, focused)",
            "The launcher's page is stuck in: Error | at loop (app://launcher/renderer.js:1:200) | at x",
            "The launcher's page responds again after 42.5 s",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn says_when_no_script_runs_and_when_the_stack_cant_be_read() {
    let win = FakeWindow::new(Frame::Never, false, true, false);
    let (log, lines) = collector();
    let (now, _) = clock(0.0);
    let watch = watch_window(win.clone(), log, now, 5000.0);
    watch.unresponsive();
    tokio::time::sleep(Duration::from_millis(5000)).await;
    flush().await;
    watch.render_process_gone(&gone("crashed", -1073741819.0));
    *win.frame.lock().unwrap() = Frame::Resolve(None);
    watch.unresponsive();
    flush().await;
    assert_eq!(
        *lines.lock().unwrap(),
        vec![
            "The launcher's page stopped responding (window hidden, minimized, not focused)",
            "The launcher's page: no JavaScript ran in 5 s (stuck outside scripts)",
            "The launcher's page process ended: crashed, exit code -1073741819",
            "The launcher's page stopped responding (window hidden, minimized, not focused)",
            "The launcher's page: its JavaScript stack could not be read",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_process_gone_without_an_exit_code_says_none() {
    // WebKitGTK says why the page's process ended but gives no exit code (app/src/linux/webview.rs).
    let (log, lines) = collector();
    let (now, _) = clock(0.0);
    let watch = watch_window(FakeWindow::new(Frame::Never, true, false, true), log, now, 5000.0);
    watch.render_process_gone(&gone("oom", f64::NAN));
    assert_eq!(*lines.lock().unwrap(), vec!["The launcher's page process ended: oom"]);
}

#[tokio::test(start_paused = true)]
async fn reads_no_stack_where_the_web_view_cannot_give_it() {
    let win = FakeWindow::new(Frame::None, true, false, true);
    assert_eq!(page_stack(win.as_ref(), ppo_main::hang_watch::STACK_WAIT_MS).await, None);
}

// describe("watchChildProcesses")

#[test]
fn logs_a_process_that_ended_badly_not_one_that_closed() {
    let (log, lines) = collector();
    let child_process_gone = watch_child_processes(log);
    let details = |process_type: &str, name: Option<&str>, reason: &str, exit_code: f64| GoneDetails {
        reason: reason.to_string(),
        exit_code,
        process_type: Some(process_type.to_string()),
        name: name.map(str::to_string),
    };
    child_process_gone(&details("GPU", None, "crashed", 34.0));
    child_process_gone(&details("Utility", Some("Network Service"), "clean-exit", 0.0));
    child_process_gone(&details("Utility", Some("Audio Service"), "killed", 1.0));
    assert_eq!(
        *lines.lock().unwrap(),
        vec!["The launcher's GPU process ended: crashed, exit code 34", "The launcher's Utility (Audio Service) process ended: killed, exit code 1"]
    );
}

// describe("watchMainLoop")

#[tokio::test(start_paused = true)]
async fn logs_the_main_process_running_nothing_for_a_while() {
    let (log, lines) = collector();
    let (now, time) = clock(0.0);
    let stop = watch_main_loop(log, MainLoopOptions { every_ms: 1000.0, log_over_ms: 3000.0, now });
    let advance = |ms: u64| async move {
        tokio::time::sleep(Duration::from_millis(ms)).await;
        flush().await;
    };
    *time.lock().unwrap() = 1000.0;
    advance(1000).await;
    *time.lock().unwrap() = 3500.0; // 1.5 s late: not logged
    advance(1000).await;
    *time.lock().unwrap() = 11_500.0; // 7 s late
    advance(1000).await;
    stop.stop();
    assert_eq!(*lines.lock().unwrap(), vec!["The launcher's main process ran nothing for 7.0 s (busy, or the computer slept)"]);
}

// watch_window_thread (bug report #807)

type Queued = Arc<Mutex<Vec<Box<dyn FnOnce() + Send>>>>;

/// A window thread that runs what was posted to it only when the test says so.
fn window_thread() -> (PostToWindowThread, Queued) {
    let queued: Queued = Arc::default();
    let posted = queued.clone();
    (
        Arc::new(move |work| {
            posted.lock().unwrap().push(work);
            true
        }),
        queued,
    )
}

fn run_queued(queued: &Queued) {
    let work: Vec<_> = queued.lock().unwrap().drain(..).collect();
    for work in work {
        work();
    }
}

#[tokio::test(start_paused = true)]
async fn logs_the_window_thread_running_nothing_for_a_while() {
    let (log, lines) = collector();
    let (post, queued) = window_thread();
    let stop = watch_window_thread(log, post, WindowThreadOptions { every_ms: 2000, log_over_ms: 5000, stuck_ms: 30_000 });
    let advance = |ms: u64| async move {
        tokio::time::sleep(Duration::from_millis(ms)).await;
        flush().await;
    };
    // Asked at 2 s and answered at once, then at 4 s and answered 3 s later: nothing.
    advance(2000).await;
    run_queued(&queued);
    advance(2000).await;
    advance(3000).await;
    run_queued(&queued);
    // Asked at 9 s, answered 12 s later.
    advance(2000).await;
    advance(12_000).await;
    run_queued(&queued);
    // Asked at 23 s: still nothing at 53 s, the answer at 141 s.
    advance(2000).await;
    advance(30_000).await;
    advance(88_000).await;
    run_queued(&queued);
    flush().await;
    stop.stop();
    assert_eq!(
        *lines.lock().unwrap(),
        vec![
            "The launcher's window thread ran nothing for 12.0 s (the window and every call from its page waited; or the computer slept)",
            "The launcher's window thread has run nothing for 30.0 s: the window and every call from its page wait for it",
            "The launcher's window thread ran nothing for 118.0 s (the window and every call from its page waited; or the computer slept)",
        ]
    );
}

// watch_blocking_pool (card of 2026-12-19)

#[test]
fn logs_the_blocking_threads_starting_nothing_for_a_while() {
    // One blocking thread, held by a file call that does not end until the test says so: the runtime's own tasks
    // (the watch's timer) go on meanwhile. Real time, in milliseconds.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().max_blocking_threads(1).build().unwrap();
    let lines = runtime.block_on(async {
        let (log, lines) = collector();
        let stop = watch_blocking_pool(log, WindowThreadOptions { every_ms: 20, log_over_ms: 150, stuck_ms: 400 });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(lines.lock().unwrap().is_empty(), "a free blocking thread logs nothing");
        let (release, held) = std::sync::mpsc::channel::<()>();
        let call = tokio::task::spawn_blocking(move || held.recv());
        tokio::time::sleep(Duration::from_millis(600)).await;
        release.send(()).unwrap();
        let _ = call.await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        stop.stop();
        let lines = lines.lock().unwrap().clone();
        lines
    });
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0], "The launcher's blocking threads have started nothing for 0.4 s: every file and network call waits for them");
    assert!(lines[1].starts_with("The launcher's blocking threads started nothing for 0."), "{}", lines[1]);
    assert!(lines[1].ends_with(" s (every file and network call waited; or the computer slept)"), "{}", lines[1]);
}

// watch_call

#[tokio::test(start_paused = true)]
async fn names_a_call_from_the_page_that_takes_over_20_s() {
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = |line: &str| lines.lock().unwrap().push(line.to_string());
    let quick = watch_call(log, "getSettings", 20_000, async {
        tokio::time::sleep(Duration::from_millis(5000)).await;
        1
    })
    .await;
    assert_eq!(quick, 1);
    assert!(lines.lock().unwrap().is_empty());
    let slow = watch_call(log, "prepareRoomLaunch", 20_000, async {
        tokio::time::sleep(Duration::from_millis(131_500)).await;
        2
    })
    .await;
    assert_eq!(slow, 2);
    assert_eq!(
        *lines.lock().unwrap(),
        vec![
            "The page's call prepareRoomLaunch has no answer after 20.0 s",
            "The page's call prepareRoomLaunch answered after 131.5 s",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn the_window_thread_watch_ends_with_the_app() {
    let (log, lines) = collector();
    let (post, queued) = window_thread();
    let _stop = watch_window_thread(log, post, WindowThreadOptions::default());
    tokio::time::sleep(Duration::from_millis(2000)).await;
    flush().await;
    // The app quit: what was posted is dropped unrun, and nothing more is asked or logged.
    queued.lock().unwrap().clear();
    tokio::time::sleep(Duration::from_millis(60_000)).await;
    flush().await;
    assert!(queued.lock().unwrap().is_empty());
    assert!(lines.lock().unwrap().is_empty());
}

// tests/golden/watchers.json

fn strings(value: &Value) -> Vec<String> {
    value.as_array().unwrap().iter().map(|line| line.as_str().unwrap().to_string()).collect()
}

#[test]
fn golden_driver_event_lines() {
    let golden = common::golden("watchers");
    let table: Vec<(f64, [i64; 6])> = golden["events"]["local"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row[0].as_f64().unwrap(), serde_json::from_value(row[1].clone()).unwrap()))
        .collect();
    // The zone the golden file was made in.
    let local = |ms: f64| table.iter().find(|(at, _)| *at == ms).unwrap_or_else(|| panic!("no local time for {ms}")).1;
    let cases = golden["events"]["cases"].as_array().unwrap();
    assert!(cases.len() > 150);
    for case in cases {
        assert_eq!(driver_event_lines_in(case[0].as_str().unwrap(), &local), strings(&case[1]), "{}", case[0]);
    }
}

#[test]
fn golden_kernel_gpu_event_lines() {
    let golden = common::golden("watchers");
    let cases = golden["kernel"].as_array().unwrap();
    assert!(cases.len() > 40);
    for case in cases {
        let text = case[0].as_str().unwrap();
        let (ours, theirs) = (kernel_gpu_event_lines(text), strings(&case[1]));
        if ours != theirs {
            let extra: Vec<_> = ours.iter().filter(|line| !theirs.contains(line)).collect();
            let missing: Vec<_> = theirs.iter().filter(|line| !ours.contains(line)).collect();
            panic!("kept and not in the recording: {extra:?}\nnot kept: {missing:?}");
        }
    }
    assert_eq!(driver_events_query(), golden["query"].as_str().unwrap());
}

#[test]
fn golden_drawing_info() {
    let golden = common::golden("watchers");
    let drawing = &golden["drawing"];
    for case in drawing["gpu"].as_array().unwrap() {
        let status = if case[0].is_null() { None } else { Some(&case[0]) };
        assert_eq!(describe_gpu_status(status), case[1].as_str().unwrap(), "{}", case[0]);
    }
    for case in drawing["session"].as_array().unwrap() {
        let env = |name: &str| case["env"][name].as_str().map(str::to_string);
        let switch = |name: &str| case["switches"][name].as_str().unwrap_or("").to_string();
        assert_eq!(describe_display_session(&env, &switch), case["text"].as_str().unwrap(), "{case}");
    }
    let display = |value: &Value| DisplayLike {
        id: value["id"].as_f64().unwrap(),
        width: value["size"]["width"].as_f64().unwrap(),
        height: value["size"]["height"].as_f64().unwrap(),
        scale_factor: value["scaleFactor"].as_f64().unwrap(),
        display_frequency: value["displayFrequency"].as_f64(),
    };
    for case in drawing["displays"].as_array().unwrap() {
        let list: Vec<DisplayLike> = case["list"].as_array().unwrap().iter().map(display).collect();
        let own = (!case["own"].is_null()).then(|| display(&case["own"]));
        assert_eq!(describe_displays(&list, own.as_ref()), case["text"].as_str().unwrap(), "{case}");
    }
    assert_eq!(drawing["gpu"].as_array().unwrap().len() + drawing["session"].as_array().unwrap().len() + drawing["displays"].as_array().unwrap().len(), 236);
}

#[tokio::test(start_paused = true)]
async fn golden_window_watch() {
    let golden = common::golden("watchers");
    let wait_ms = golden["hang"]["waitMs"].as_f64().unwrap();
    let scenarios = golden["hang"]["window"].as_array().unwrap();
    assert_eq!(scenarios.len(), 40);
    for scenario in scenarios {
        let win = FakeWindow::new(Frame::None, true, false, true);
        let (log, lines) = collector();
        let (now, time) = clock(1000.0);
        let watch = watch_window(win.clone(), log, now, wait_ms);
        for step in scenario["steps"].as_array().unwrap() {
            match step["op"].as_str().unwrap() {
                "state" => {
                    let flag = |name: &str| step[name].as_bool().unwrap();
                    *win.state.lock().unwrap() = (flag("visible"), flag("minimized"), flag("focused"));
                }
                "frame" => {
                    let text = step["text"].as_str().unwrap().to_string();
                    *win.frame.lock().unwrap() = match step["kind"].as_str().unwrap() {
                        "none" => Frame::None,
                        "resolve" => Frame::Resolve(Some(text)),
                        "empty" => Frame::Resolve(Some(String::new())),
                        "undefined" => Frame::Resolve(None),
                        "reject" => Frame::Reject,
                        "never" => Frame::Never,
                        "slow" => Frame::Slow(text, step["afterMs"].as_u64().unwrap()),
                        other => panic!("{other}"),
                    };
                }
                "unresponsive" => watch.unresponsive(),
                "responsive" => watch.responsive(),
                "gone" => watch.render_process_gone(&gone(step["reason"].as_str().unwrap(), step["exitCode"].as_f64().unwrap())),
                "now" => *time.lock().unwrap() += step["add"].as_f64().unwrap(),
                "wait" => tokio::time::sleep(Duration::from_millis(step["ms"].as_u64().unwrap())).await,
                other => panic!("{other}"),
            }
            flush().await;
        }
        assert_eq!(*lines.lock().unwrap(), strings(&scenario["lines"]), "{}", scenario["steps"]);
    }
}

#[test]
fn golden_child_processes() {
    let golden = common::golden("watchers");
    let cases = golden["hang"]["gone"].as_array().unwrap();
    assert_eq!(cases.len(), 40);
    for case in cases {
        let details = &case["details"];
        let (log, lines) = collector();
        watch_child_processes(log)(&GoneDetails {
            reason: details["reason"].as_str().unwrap().to_string(),
            exit_code: details["exitCode"].as_f64().unwrap(),
            process_type: details["type"].as_str().map(str::to_string),
            name: details["name"].as_str().map(str::to_string),
        });
        assert_eq!(*lines.lock().unwrap(), strings(&case["lines"]), "{details}");
    }
}

#[tokio::test(start_paused = true)]
async fn golden_main_loop() {
    let golden = common::golden("watchers");
    let cases = golden["hang"]["loops"].as_array().unwrap();
    assert_eq!(cases.len(), 30);
    for case in cases {
        let every_ms = case["everyMs"].as_f64().unwrap();
        let times: Vec<f64> = case["times"].as_array().unwrap().iter().map(|t| t.as_f64().unwrap()).collect();
        let (log, lines) = collector();
        let read = Arc::new(AtomicUsize::new(0));
        let (at, clock_times) = (read.clone(), times.clone());
        let now: Now = Arc::new(move || clock_times[at.fetch_add(1, Ordering::SeqCst).min(clock_times.len() - 1)]);
        let stop = watch_main_loop(log, MainLoopOptions { every_ms, log_over_ms: case["logOverMs"].as_f64().unwrap(), now });
        // The clock is read once at the start and once per turn of the timer.
        tokio::time::sleep(Duration::from_millis(every_ms as u64 * (times.len() as u64 - 1) + 1)).await;
        flush().await;
        stop.stop();
        flush().await;
        assert_eq!(read.load(Ordering::SeqCst), times.len(), "{case}");
        assert_eq!(*lines.lock().unwrap(), strings(&case["lines"]), "{case}");
    }
}

// The texts of gpu-driver-events.txt, with the programs' answers given.

type Run = (String, Vec<String>, ExecOptions);

fn runner(answers: Vec<ExecOutcome>) -> (impl Fn(String, Vec<String>, ExecOptions) -> BoxFuture<'static, ExecOutcome> + Send + Sync, Arc<Mutex<Vec<Run>>>) {
    let runs = Arc::new(Mutex::new(Vec::new()));
    let (seen, answers) = (runs.clone(), Mutex::new(answers.into_iter()));
    let run = move |file: String, args: Vec<String>, options: ExecOptions| {
        seen.lock().unwrap().push((file, args, options));
        let answer = answers.lock().unwrap().next().expect("an answer for each run");
        async move { answer }.boxed()
    };
    (run, runs)
}

fn outcome(error: Option<&str>, stdout: &str) -> ExecOutcome {
    ExecOutcome { error: error.map(str::to_string), stdout: stdout.to_string(), stderr: String::new() }
}

const WINDOWS_HEADER: &str = "Display driver events in the Windows System log, the last 14 days (local time). Display 4101 = the driver \
                              stopped responding and Windows reset it (TDR); nvlddmkm 13/153, amdkmdag, igfx = the driver's own errors.\n\n";
const KERNEL_HEADER: &str = "Graphics driver hangs, resets and faults in the kernel log, the last 14 days (local time). amdgpu \"ring ... \
                             timeout\" + \"Process information\" = the program whose GPU work hung; \"GPU reset\" = the driver reset the GPU \
                             (Mesa then closes OpenGL programs: \"context is lost\").\n\n";

#[tokio::test]
async fn the_windows_text_is_wevtutils_events_or_its_failure() {
    let (run, runs) = runner(vec![
        outcome(None, &format!("{NVLDDMKM_153}{DISPLAY_4101}")),
        outcome(None, ""),
        // An error counts whatever was printed.
        outcome(Some("Command failed: wevtutil qe\nAccess is denied.\r\n"), NVLDDMKM_153),
    ]);
    assert_eq!(
        driver_events_text_with(&run).await,
        format!(
            "{WINDOWS_HEADER}{} Display 4101 Warning: Display driver nvlddmkm stopped responding and has successfully recovered.\n{} nvlddmkm \
             153 Error: \\Device\\00000430 | Error occurred on GPUID: 100\n",
            local("2026-11-26T13:24:39.6223384Z"),
            local("2026-11-26T13:25:11.8396241Z")
        )
    );
    assert_eq!(driver_events_text_with(&run).await, format!("{WINDOWS_HEADER}none\n"));
    assert_eq!(
        driver_events_text_with(&run).await,
        format!("{WINDOWS_HEADER}wevtutil failed: Command failed: wevtutil qe\nAccess is denied.\r\n\n")
    );
    let runs = runs.lock().unwrap();
    let (file, args, options) = &runs[0];
    assert_eq!(file, "wevtutil");
    assert_eq!(
        *args,
        vec![
            "qe".to_string(),
            "System".to_string(),
            format!("/q:{}", driver_events_query()),
            "/f:RenderedXml".to_string(),
            "/c:200".to_string(),
            "/rd:true".to_string()
        ]
    );
    assert_eq!((options.timeout_ms, options.max_buffer, options.windows_hide), (5000, 16 * 1024 * 1024, true));
}

#[tokio::test]
async fn the_linux_text_is_the_journals_lines_or_dmesgs_or_why_neither() {
    let journal = JOURNAL.join("\n");
    // The journal answers.
    let (run, runs) = runner(vec![outcome(None, &journal)]);
    assert_eq!(kernel_gpu_events_text_with(&run).await, format!("{KERNEL_HEADER}journalctl:\n{}\n", kernel_gpu_event_lines(&journal).join("\n")));
    {
        let runs = runs.lock().unwrap();
        let (file, args, options) = &runs[0];
        assert_eq!(file, "journalctl");
        assert_eq!(*args, ["_TRANSPORT=kernel", "--since=-14d", "--no-pager", "-q", "-o", "short-iso", "--no-hostname"]);
        assert_eq!((options.timeout_ms, options.max_buffer, options.windows_hide), (5000, 64 * 1024 * 1024, false));
    }
    // What it printed counts although it ended with an error; lines of no GPU event are "none".
    let (run, _) = runner(vec![outcome(Some("Command failed: journalctl"), "t kernel: usb 1-1: new device\n")]);
    assert_eq!(kernel_gpu_events_text_with(&run).await, format!("{KERNEL_HEADER}journalctl:\nnone\n"));
    // No journal: dmesg.
    let (run, runs) = runner(vec![outcome(Some("spawn journalctl ENOENT"), ""), outcome(None, "t kernel: [drm] GPU HANG: ecode\n")]);
    assert_eq!(kernel_gpu_events_text_with(&run).await, format!("{KERNEL_HEADER}dmesg:\nt kernel: [drm] GPU HANG: ecode\n"));
    {
        let runs = runs.lock().unwrap();
        assert_eq!(runs[1].0, "dmesg");
        assert_eq!(runs[1].1, ["--time-format", "iso"]);
    }
    // Neither.
    let (run, _) = runner(vec![outcome(None, " \n"), outcome(Some("Command failed: dmesg --time-format iso\ndmesg: read kernel buffer failed\n"), "")]);
    assert_eq!(
        kernel_gpu_events_text_with(&run).await,
        format!(
            "{KERNEL_HEADER}journalctl: nothing (no permission to read the kernel log?)\ndmesg failed: Command failed: dmesg --time-format \
             iso\ndmesg: read kernel buffer failed\n\n"
        )
    );
}

// Beside Node itself.

#[test]
fn an_events_time_is_shown_as_node_shows_it() {
    let times = [
        "2026-11-26T13:25:11.8396241Z",
        "2026-01-01T00:00:00.000000000Z",
        "2026-11-26T13:25:11.5+02:00",
        "2026-03-29T00:59:59.9999999Z",
        "2026-03-29T01:00:00.0000000Z",
        "2026-10-25T00:30:00.0000000Z",
        // No zone: this PC's own time.
        "2026-11-26T13:25:11",
        "2026-07-01T23:59:59.999",
        // A date alone is UTC.
        "2026-11-26",
        "not a time",
        "2026-13-45T00:00:00Z",
    ];
    let script = "const two = (n) => String(n).padStart(2, '0'); process.stdout.write(JSON.stringify(process.argv.slice(1).map((text) => { \
                  const d = new Date(text); return Number.isNaN(d.getTime()) ? text : `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} \
                  ${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`; })))";
    let Some(output) = common::node_eval(script, &times) else { return };
    let node: Vec<String> = serde_json::from_str(&output).unwrap();
    for (time, expected) in times.iter().zip(node) {
        let lines = driver_event_lines(&format!("<Event><System><TimeCreated SystemTime='{time}'/></System></Event>"));
        assert_eq!(lines, vec![format!("{expected} ? ? level null")], "{time}");
    }
}

#[tokio::test]
async fn a_program_is_run_and_its_failure_told_as_node_does() {
    let text = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // file, args, timeout, maxBuffer, whether what it printed is compared too
    let cases: Vec<(&str, Vec<String>, u64, usize, bool)> = if cfg!(windows) {
        vec![
            ("cmd", text(&["/c", "echo out"]), 0, 1024, true),
            ("cmd", text(&["/c", "echo out& echo err 1>&2& exit 2"]), 5000, 1024, true),
            ("cmd", text(&["/c", "exit 3"]), 5000, 1024, true),
            ("cmd", text(&["/c", "echo 0123456789"]), 5000, 4, true),
            ("cmd", text(&["/c", "echo 0123456789 1>&2"]), 5000, 4, true),
            ("ppo-main-no-such-program", text(&["a", "b c"]), 5000, 1024, true),
            ("ppo-main-no-such-program", vec![], 0, 1024, true),
            ("ping", text(&["-n", "6", "127.0.0.1"]), 400, 1024 * 1024, false),
        ]
    } else {
        vec![
            ("sh", text(&["-c", "echo out"]), 0, 1024, true),
            ("sh", text(&["-c", "echo out; echo err 1>&2; exit 2"]), 5000, 1024, true),
            ("sh", text(&["-c", "exit 3"]), 5000, 1024, true),
            ("sh", text(&["-c", "echo 0123456789"]), 5000, 4, true),
            ("sh", text(&["-c", "echo 0123456789 1>&2"]), 5000, 4, true),
            ("ppo-main-no-such-program", text(&["a", "b c"]), 5000, 1024, true),
            ("ppo-main-no-such-program", vec![], 0, 1024, true),
            ("sleep", text(&["6"]), 400, 1024 * 1024, false),
        ]
    };
    let shown: Vec<Value> = cases.iter().map(|(file, args, timeout, max, _)| json!([file, args, timeout, max])).collect();
    let script = "const { execFile } = require('child_process'); const cases = JSON.parse(process.argv[1]); const out = []; \
                  const next = (i) => { if (i === cases.length) { process.stdout.write(JSON.stringify(out)); return; } \
                  const [file, args, timeout, maxBuffer] = cases[i]; execFile(file, args, { timeout, maxBuffer, windowsHide: true }, \
                  (err, stdout, stderr) => { out.push([err ? err.message : null, stdout, stderr]); next(i + 1); }); }; next(0);";
    let Some(output) = common::node_eval(script, &[&serde_json::to_string(&shown).unwrap()]) else { return };
    let node: Vec<(Option<String>, String, String)> = serde_json::from_str(&output).unwrap();
    for ((file, args, timeout_ms, max_buffer, whole), (error, stdout, stderr)) in cases.into_iter().zip(node) {
        let ours = exec_file(file, &args, ExecOptions { timeout_ms, max_buffer, windows_hide: true }).await;
        assert_eq!(ours.error, error, "{file} {args:?}");
        if whole {
            assert_eq!((ours.stdout, ours.stderr), (stdout, stderr), "{file} {args:?}");
        }
    }
}
