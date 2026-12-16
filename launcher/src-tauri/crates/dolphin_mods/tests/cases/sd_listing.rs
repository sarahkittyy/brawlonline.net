//! Cases of src/sd_listing.rs.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ppo_common::node_error::NodeError;
use ppo_dolphin_mods::sd_listing::*;
use ppo_dolphin_mods::types::ModSdCardCheck;

use crate::common::rt;

fn root_a() -> String {
    "a".repeat(64)
}
fn root_b() -> String {
    "b".repeat(64)
}
fn differs() -> ModSdCardCheck {
    ModSdCardCheck::Differs { bytes: 2.0 * 1024.0 * 1024.0, files: 31.0, names: vec!["rex_/a.pac".into()], files_known: true }
}

// describe("parseSdCompare")

#[test]
fn reads_dolphintool_sdcompare_s_answer() {
    assert_eq!(
        parse_sd_compare("{\"bytes\":1966080,\"files\":31,\"filesKnown\":true,\"names\":[\"REX_\\/PF\\/MOVIE\\/OPMovie.thp\"]}\n"),
        Some(ModSdCardCheck::Differs { bytes: 1966080.0, files: 31.0, names: vec!["REX_/PF/MOVIE/OPMovie.thp".into()], files_known: true })
    );
    assert!(matches!(
        parse_sd_compare("{\"bytes\":10,\"files\":0,\"filesKnown\":false,\"names\":[]}"),
        Some(ModSdCardCheck::Differs { files_known: false, .. })
    ));
}

#[test]
fn refuses_anything_else() {
    assert_eq!(parse_sd_compare(""), None);
    assert_eq!(parse_sd_compare("Error: the listing is of another card"), None);
    assert_eq!(parse_sd_compare("{\"bytes\":\"1\",\"files\":2,\"names\":[]}"), None);
    assert_eq!(parse_sd_compare("[]"), None);
}

// describe("checkRoomCard")

#[test]
fn asks_nothing_when_the_cards_are_the_same_or_one_side_has_none() {
    let calls = Arc::new(AtomicUsize::new(0));
    let check = |own: Option<&str>, room: &str| {
        let c = calls.clone();
        rt().block_on(check_room_card(
            own,
            room,
            move || async move {
                c.fetch_add(1, Ordering::SeqCst);
                Ok(Some(vec![1]))
            },
            |_| async { Ok(differs()) },
            None,
        ))
    };
    assert_eq!(check(Some(&root_a()), &root_a()), ModSdCardCheck::Same);
    assert_eq!(check(None, &root_a()), ModSdCardCheck::Same);
    assert_eq!(check(Some(&root_a()), ""), ModSdCardCheck::Same);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn names_what_differs_from_the_host_s_listing() {
    let seen = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let s = seen.clone();
    let got = rt().block_on(check_room_card(
        Some(&root_a()),
        &root_b(),
        || async { Ok(Some(vec![9, 9])) },
        move |l| async move {
            s.lock().unwrap().push(l);
            Ok(differs())
        },
        None,
    ));
    assert_eq!(got, differs());
    assert_eq!(*seen.lock().unwrap(), vec![vec![9u8, 9]]);
}

#[test]
fn asks_without_sizes_when_the_listing_is_missing_or_unusable() {
    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let l = logs.clone();
    let log = move |m: &str| l.lock().unwrap().push(m.to_owned());
    // A host on an older launcher: nothing on the server.
    let got = rt().block_on(check_room_card(Some(&root_a()), &root_b(), || async { Ok(None) }, |_| async { Ok(differs()) }, None));
    assert_eq!(got, ModSdCardCheck::Unknown);
    // The server unreachable.
    let got = rt().block_on(check_room_card(
        Some(&root_a()),
        &root_b(),
        || async { Err(NodeError::plain("network")) },
        |_| async { Ok(differs()) },
        Some(&log),
    ));
    assert_eq!(got, ModSdCardCheck::Unknown);
    // A listing DolphinTool refuses (another card's, malformed).
    let got = rt().block_on(check_room_card(
        Some(&root_a()),
        &root_b(),
        || async { Ok(Some(vec![1])) },
        |_| async { Err(NodeError::plain("Error: the listing is of another card")) },
        Some(&log),
    ));
    assert_eq!(got, ModSdCardCheck::Unknown);
    assert_eq!(logs.lock().unwrap().len(), 2);
}

#[test]
fn asks_nothing_when_nothing_would_download() {
    let none = ModSdCardCheck::Differs { bytes: 0.0, files: 0.0, names: vec![], files_known: true };
    let got = rt().block_on(check_room_card(
        Some(&root_a()),
        &root_b(),
        || async { Ok(Some(vec![1])) },
        move |_| async move { Ok(none) },
        None,
    ));
    assert_eq!(got, ModSdCardCheck::Same);
}
