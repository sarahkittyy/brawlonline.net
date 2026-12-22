//! `crash_log`'s cases.

use crate::support::{list, read, write, TempDir};
use chrono::{Local, TimeZone};
use ppo_dolphin_base::crash_log::{is_abnormal_exit, keep_crash_log, keep_emissary_log, slow_disc_ms, CRASH_LOGS_KEPT, EMISSARY_LOGS_KEPT};
use ppo_dolphin_base::node_path;

/// `new Date(year, month - 1, day, hour, minute, second)`: local time.
fn local(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> Option<chrono::DateTime<Local>> {
    Some(Local.with_ymd_and_hms(year, month, day, hour, minute, second).unwrap())
}

// crash log

#[test]
fn treats_a_non_zero_code_or_a_signal_as_abnormal() {
    assert!(!is_abnormal_exit(Some(0), None));
    assert!(is_abnormal_exit(Some(1), None));
    assert!(is_abnormal_exit(Some(0xcfffffff), None));
    assert!(is_abnormal_exit(None, Some("SIGSEGV")));
}

#[tokio::test]
async fn copies_dolphin_log_and_keeps_only_the_newest_crash_logs() {
    let tmp = TempDir::new("crash-log-");
    let dir = tmp.str();
    let mut written: Vec<String> = Vec::new();
    for i in 0..CRASH_LOGS_KEPT + 2 {
        write(&tmp.join(&["dolphin.log"]), format!("run {i}\n"));
        let dest = keep_crash_log(&dir, local(2026, 10, 11, 14, 10 + i as u32, 5)).await;
        assert!(dest.is_some());
        written.push(node_path::basename(&dest.unwrap()));
    }
    assert_eq!(written[0], "crash-2026-10-11-141005.log");

    let left: Vec<String> = list(&dir).into_iter().filter(|n| n.starts_with("crash-")).collect();
    assert_eq!(left, written[written.len() - CRASH_LOGS_KEPT..]);
    assert_eq!(read(&tmp.join(&[&left[left.len() - 1]])), format!("run {}\n", CRASH_LOGS_KEPT + 1));
    // The run's own log stays for Dolphin to rotate.
    assert_eq!(read(&tmp.join(&["dolphin.log"])), format!("run {}\n", CRASH_LOGS_KEPT + 1));
}

#[tokio::test]
async fn keeps_emissary_recomp_runs_logs_apart_from_the_crash_logs() {
    let tmp = TempDir::new("crash-log-");
    let dir = tmp.str();
    write(&tmp.join(&["dolphin.log"]), "crashed\n");
    keep_crash_log(&dir, local(2026, 11, 30, 0, 1, 0)).await;
    for i in 0..EMISSARY_LOGS_KEPT + 1 {
        write(&tmp.join(&["dolphin.log"]), format!("recomp {i}\n"));
        keep_emissary_log(&dir, local(2026, 11, 30, 0, 10 + i as u32, 0)).await;
    }
    assert_eq!(
        list(&dir),
        vec![
            "crash-2026-11-30-000100.log",
            "dolphin.log",
            "emissary-2026-11-30-001100.log",
            "emissary-2026-11-30-001200.log",
            "emissary-2026-11-30-001300.log",
        ]
    );
    assert_eq!(read(&tmp.join(&["emissary-2026-11-30-001300.log"])), format!("recomp {EMISSARY_LOGS_KEPT}\n"));
}

#[tokio::test]
async fn adds_up_the_runs_slow_disc_reads() {
    let tmp = TempDir::new("crash-log-");
    let dir = tmp.str();
    write(
        &tmp.join(&["dolphin.log"]),
        "05:59:399 Core\\HW\\DVD\\DVDThread.cpp:55 W[CORE]: DVD: reading 31744 bytes at 0x17400 of the disc image took 10876 ms (the drive it is on may have been asleep)\n\
         05:59:405 Core\\StallTracer.cpp:534 W[CORE]: Stall over: 10876 ms without an emulated field; CPU time in it: cpu 0 ms gpu 0 ms ui 0 ms\n\
         06:00:000 Core\\HW\\DVD\\DVDThread.cpp:216 W[CORE]: DVD: the read that keeps the disc image's drive awake took 4000 ms (read 2 since the disc went in)\n\
         06:12:827 Core\\HW\\DVD\\DVDThread.cpp:55 W[CORE]: DVD: reading 31744 bytes at 0x1f000 of the disc image took 13428 ms (the drive it is on may have been asleep)\n",
    );
    assert_eq!(slow_disc_ms(&dir).await, 10876 + 13428);
    write(&tmp.join(&["dolphin.log"]), "a run with a fast drive\n");
    assert_eq!(slow_disc_ms(&dir).await, 0);
    assert_eq!(slow_disc_ms(&tmp.join(&["missing"])).await, 0);
}

#[tokio::test]
async fn does_nothing_without_a_log() {
    let tmp = TempDir::new("crash-log-");
    let dir = tmp.str();
    assert!(keep_crash_log(&tmp.join(&["missing"]), None).await.is_none());
    assert!(keep_crash_log(&dir, None).await.is_none());
    assert!(keep_emissary_log(&dir, None).await.is_none());
    assert!(list(&dir).is_empty());
}
