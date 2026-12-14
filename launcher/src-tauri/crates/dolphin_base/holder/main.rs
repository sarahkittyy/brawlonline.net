//! A stand-in for another program that has a file open: `ppo-file-holder <file> <share>` opens
//! `<file>` for reading with the share mode `<share>` (`rw`: FILE_SHARE_READ | FILE_SHARE_WRITE,
//! `rwd`: those and FILE_SHARE_DELETE), prints `held` and keeps it open until its standard input
//! ends (the caller closes it, or exits), then exits 0. Exits 2 when the file cannot be opened.
//! The golden scripts and the tests of deletes start it; it is never a real program.

use std::io::{Read, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        eprintln!("ppo-file-holder <file> rw|rwd");
        std::process::exit(2);
    }
    let held = open(&args[0], &args[1]);
    let Some(held) = held else {
        eprintln!("cannot open {}", args[0]);
        std::process::exit(2);
    };
    let mut out = std::io::stdout();
    let _ = out.write_all(b"held\n");
    let _ = out.flush();
    let mut rest = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut rest);
    drop(held);
}

#[cfg(windows)]
fn open(file: &str, share: &str) -> Option<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_SHARE_READ 1, FILE_SHARE_WRITE 2, FILE_SHARE_DELETE 4.
    let mode = match share {
        "rw" => 1 | 2,
        "rwd" => 1 | 2 | 4,
        _ => return None,
    };
    std::fs::OpenOptions::new().read(true).share_mode(mode).open(file).ok()
}

#[cfg(not(windows))]
fn open(file: &str, _share: &str) -> Option<std::fs::File> {
    std::fs::File::open(file).ok()
}
