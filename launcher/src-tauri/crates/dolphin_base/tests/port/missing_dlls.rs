//! missing_dlls.test.ts, and the golden file of tests/golden/tools.golden.ts.

use crate::support::{golden, strings, write, TempDir};
use ppo_dolphin_base::missing_dlls::{find_missing_dlls, read_pe, PeInfo};
use ppo_dolphin_base::types::{MissingDll, MissingDllProblem};

const AMD64: u16 = 0x8664;
const I386: u16 = 0x14c;

/// A minimal PE file: one section holding the import directory and the DLL names.
fn make_pe(machine: u16, imports: &[&str]) -> Vec<u8> {
    let pe_at = 0x40;
    let optional_size = 240; // PE32+: 112 bytes of fields, then 16 data directories
    let section_table = pe_at + 24 + optional_size;
    let raw = 0x200;
    let va = 0x1000;
    let descriptors = (imports.len() + 1) * 20;
    let names: Vec<Vec<u8>> = imports.iter().map(|n| [n.as_bytes(), b"\0"].concat()).collect();
    let section_size = descriptors + names.iter().map(Vec::len).sum::<usize>();
    let mut buf = vec![0u8; raw + section_size];
    let w16 = |buf: &mut Vec<u8>, value: usize, at: usize| buf[at..at + 2].copy_from_slice(&(value as u16).to_le_bytes());
    let w32 = |buf: &mut Vec<u8>, value: usize, at: usize| buf[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
    w16(&mut buf, 0x5a4d, 0);
    w32(&mut buf, pe_at, 0x3c);
    w32(&mut buf, 0x4550, pe_at);
    w16(&mut buf, machine as usize, pe_at + 4);
    w16(&mut buf, 1, pe_at + 6);
    w16(&mut buf, optional_size, pe_at + 20);
    let optional = pe_at + 24;
    w16(&mut buf, 0x20b, optional);
    w32(&mut buf, va, optional + 112 + 8); // import directory
    w32(&mut buf, descriptors, optional + 112 + 12);
    w32(&mut buf, section_size, section_table + 8);
    w32(&mut buf, va, section_table + 12);
    w32(&mut buf, section_size, section_table + 16);
    w32(&mut buf, raw, section_table + 20);
    let mut name_at = descriptors;
    for (i, name) in names.iter().enumerate() {
        w32(&mut buf, va + name_at, raw + i * 20 + 12);
        buf[raw + name_at..raw + name_at + name.len()].copy_from_slice(name);
        name_at += name.len();
    }
    buf
}

// describe("readPe")

#[test]
fn reads_the_machine_and_the_imported_dlls() {
    assert_eq!(
        read_pe(&make_pe(AMD64, &["KERNEL32.dll", "Qt6Core.dll"])).unwrap(),
        Some(PeInfo { machine: AMD64, imports: vec!["KERNEL32.dll".into(), "Qt6Core.dll".into()] })
    );
}

#[test]
fn is_null_for_a_file_that_isnt_a_pe() {
    assert_eq!(read_pe(b"not a program").unwrap(), None);
}

// describe("findMissingDlls")

struct Fixture {
    root: TempDir,
    app: String,
    system: String,
}

fn fixture() -> Fixture {
    let root = TempDir::new("missing-dlls-");
    let app = root.join(&["app"]);
    let system = root.join(&["System32"]);
    std::fs::create_dir(&app).unwrap();
    std::fs::create_dir(&system).unwrap();
    Fixture { root, app, system }
}

fn put(dir: &str, name: &str, machine: u16, imports: &[&str]) {
    write(&ppo_dolphin_base::node_path::join(&[dir, name]), make_pe(machine, imports));
}

fn dll(name: &str, imported_by: &str, problem: MissingDllProblem) -> MissingDll {
    MissingDll { name: name.into(), imported_by: imported_by.into(), problem }
}

#[tokio::test]
async fn names_the_dlls_found_nowhere_also_those_a_dll_beside_dolphin_imports() {
    let f = fixture();
    put(&f.app, "Dolphin.exe", AMD64, &["KERNEL32.dll", "Qt6Core.dll", "MFPlat.DLL", "api-ms-win-crt-heap-l1-1-0.dll"]);
    put(&f.app, "Qt6Core.dll", AMD64, &["KERNEL32.dll", "VCRUNTIME140_1.dll"]);
    put(&f.system, "KERNEL32.dll", AMD64, &[]);
    let exe = ppo_dolphin_base::node_path::join(&[&f.app, "Dolphin.exe"]);
    assert_eq!(
        find_missing_dlls(&exe, Some(&f.system), Some(&[])).await.unwrap(),
        vec![
            dll("VCRUNTIME140_1.dll", "Qt6Core.dll", MissingDllProblem::Missing),
            dll("MFPlat.DLL", "Dolphin.exe", MissingDllProblem::Missing),
        ]
    );
    assert_eq!(
        serde_json::to_value(dll("MFPlat.DLL", "Dolphin.exe", MissingDllProblem::Missing)).unwrap(),
        serde_json::json!({ "name": "MFPlat.DLL", "importedBy": "Dolphin.exe", "problem": "missing" })
    );
}

#[tokio::test]
async fn finds_a_dll_in_a_path_folder_and_reports_a_32_bit_one() {
    let f = fixture();
    let other = f.root.join(&["other"]);
    std::fs::create_dir(&other).unwrap();
    put(&f.app, "Dolphin.exe", AMD64, &["MSVCP140.dll", "VCRUNTIME140.dll"]);
    put(&other, "MSVCP140.dll", AMD64, &[]);
    put(&f.system, "VCRUNTIME140.dll", I386, &[]);
    let exe = ppo_dolphin_base::node_path::join(&[&f.app, "Dolphin.exe"]);
    let found = find_missing_dlls(&exe, Some(&f.system), Some(&[other])).await.unwrap();
    assert_eq!(found, vec![dll("VCRUNTIME140.dll", "Dolphin.exe", MissingDllProblem::NotX64)]);
    assert_eq!(serde_json::to_value(&found[0]).unwrap()["problem"], "not-x64");
}

#[tokio::test]
async fn is_empty_when_everything_is_there() {
    let f = fixture();
    put(&f.app, "Dolphin.exe", AMD64, &["Qt6Core.dll", "USER32.dll"]);
    put(&f.app, "Qt6Core.dll", AMD64, &["USER32.dll"]);
    put(&f.system, "USER32.dll", AMD64, &[]);
    let exe = ppo_dolphin_base::node_path::join(&[&f.app, "Dolphin.exe"]);
    assert_eq!(find_missing_dlls(&exe, Some(&f.system), Some(&[])).await.unwrap(), vec![]);
}

// The golden file: readPe on whole, cut and damaged files.

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn golden_read_pe() {
    let g = golden("tools");
    let cases = g["readPe"].as_array().unwrap();
    assert!(cases.len() > 300);
    let (mut read, mut failed) = (0, 0);
    for (i, case) in cases.iter().enumerate() {
        match read_pe(&bytes(case["hex"].as_str().unwrap())) {
            Ok(None) => assert!(case["out"].is_null() && case["error"].is_null(), "case {i}: not a PE here"),
            Ok(Some(pe)) => {
                assert_eq!(pe.machine as u64, case["out"]["machine"].as_u64().unwrap_or(u64::MAX), "case {i}");
                assert_eq!(pe.imports, strings(&case["out"]["imports"]), "case {i}");
                read += 1;
            }
            Err(err) => {
                assert_eq!(err.message, case["error"].as_str().unwrap_or("(no error)"), "case {i}");
                failed += 1;
            }
        }
    }
    assert!(read > 50 && failed > 50, "{read} read, {failed} failed");
}
