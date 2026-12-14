//! wad.test.ts (the last case, "is a build's disc part without DolphinTool", is with disc_info's
//! port, which it calls).

use ppo_dolphin_mods::wad::*;

use crate::common::wad::*;
use crate::common::TempDir;

struct Wads {
    dir: TempDir,
    n: std::cell::Cell<u32>,
}

impl Wads {
    fn new() -> Self {
        Wads { dir: TempDir::new("mods-wad-"), n: std::cell::Cell::new(0) }
    }
    fn write(&self, wad: &[u8]) -> String {
        let n = self.n.get();
        self.n.set(n + 1);
        let p = self.dir.join(&[&format!("game{n}.wad")]);
        std::fs::write(&p, wad).unwrap();
        p
    }
}

#[tokio::test]
async fn reads_the_tmd_after_the_header_certificates_and_ticket() {
    let w = Wads::new();
    let tmd = read_wad_tmd(&w.write(&make_wad(WadOptions::default()))).await.unwrap();
    assert_eq!(u64::from_be_bytes(tmd[0x18c..0x194].try_into().unwrap()), 0x000100014e414c45);
    assert_eq!(u16::from_be_bytes([tmd[0x1de], tmd[0x1df]]), 2);
}

#[tokio::test]
async fn is_the_same_game_whatever_its_ticket_certificates_signature_padding_and_footer() {
    let w = Wads::new();
    let a = wad_identity(&w.write(&make_wad(WadOptions::default()))).await.unwrap();
    let b = wad_identity(&w.write(&make_wad(WadOptions {
        cert_fill: 9,
        ticket_fill: 8,
        tmd_signature_fill: 0,
        tmd_padding: 0x1234,
        footer: vec![5; 0x40],
        ..WadOptions::default()
    })))
    .await
    .unwrap();
    assert_eq!(b, a);
}

#[tokio::test]
async fn is_another_game_when_what_the_machine_runs_differs() {
    let w = Wads::new();
    let a = wad_identity(&w.write(&make_wad(WadOptions::default()))).await.unwrap();
    let other = [
        make_wad(WadOptions { title_version: 3, ..WadOptions::default() }),
        make_wad(WadOptions { ios: 0x0000000100000038, ..WadOptions::default() }),
        make_wad(WadOptions { title_id: 0x000100014e414c4a, ..WadOptions::default() }),
        make_wad(WadOptions {
            contents: Some(vec![
                Content { id: 0, index: 0, kind: 1, data: b"the boot DOL".to_vec() },
                Content { id: 5, index: 1, kind: 1, data: vec![6; 100] },
            ]),
            ..WadOptions::default()
        }),
    ];
    for wad in other {
        assert_ne!(wad_identity(&w.write(&wad)).await.unwrap(), a);
    }
}

#[tokio::test]
async fn refuses_a_file_that_is_not_a_wad() {
    let w = Wads::new();
    let err = wad_identity(&w.write(b"not a WAD at all, not even close to one")).await.unwrap_err();
    assert!(err.message.contains("not a Wii WAD"));
    let wad = make_wad(WadOptions::default());
    let cut = &wad[..0x20 + 0xa00 + 0x2c0 + 0x100];
    assert!(wad_identity(&w.write(cut)).await.unwrap_err().message.contains("not a Wii WAD"));
}
