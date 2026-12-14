//! config/ini_file.test.ts, and the golden file of tests/golden/ini_file.golden.ts.

use crate::support::{golden, list, read, strings, write, TempDir};
use ppo_dolphin_base::config::ini_file::{split_interleaved_line, IniFile};
use serde_json::Value;

struct Fixture {
    tmp: TempDir,
    ini_path: String,
}

fn fixture() -> Fixture {
    let tmp = TempDir::new("ini-file-");
    let ini_path = tmp.join(&["Dolphin.ini"]);
    Fixture { tmp, ini_path }
}

/// A Dolphin.ini like the launcher's netplay one, with DefaultISO set to `iso`.
async fn dolphin_ini(ini_path: &str, iso: &str) -> IniFile {
    let mut ini = IniFile::init(ini_path).await;
    ini.get_or_create_section("Core").set("DefaultISO", iso);
    let online = ini.get_or_create_section("Online");
    online.set("ReplayDir", "C:\\Users\\player\\Documents\\Brawl Online");
    online.set("SaveReplays", "True");
    online.set("ReplayMonthlyFolders", "True");
    ini.get_or_create_section("Analytics").set("ID", "0123456789abcdef0123456789abcdef");
    ini.get_or_create_section("NetPlay").set("TraversalChoice", "traversal");
    let hints = ini.get_or_create_section("SDL_Hints");
    for i in 0..20 {
        hints.set(&format!("SDL_JOYSTICK_HINT_{i}"), "1");
    }
    ini
}

// describe("IniFile.save")

#[tokio::test(flavor = "multi_thread")]
async fn leaves_one_whole_file_when_two_saves_overlap() {
    // The launcher's isoPath subscription saved Dolphin.ini twice at once, with DefaultISO
    // values one byte apart. On Windows the two writes interleaved line by line.
    let f = fixture();
    for _round in 0..50 {
        let _ = std::fs::remove_file(&f.ini_path);
        let a = dolphin_ini(&f.ini_path, "E:\\Roms\\Wii\\SSBB_NTSC.iso").await;
        let b = dolphin_ini(&f.ini_path, "E:\\Roms\\Wii\\SSBB_NTSC2.iso").await;
        let (ra, rb) = tokio::join!(a.save(), b.save());
        ra.unwrap();
        rb.unwrap();
        let text = read(&f.ini_path);
        assert!(text == a.to_text() || text == b.to_text());
    }
    assert_eq!(list(&f.tmp.str()), vec!["Dolphin.ini"]);
}

#[tokio::test]
async fn creates_the_folder() {
    let f = fixture();
    let ini_path = f.tmp.join(&["User", "Config", "Dolphin.ini"]);
    let mut ini = IniFile::init(&ini_path).await;
    ini.get_or_create_section("Core").set("DefaultISO", "a.iso");
    ini.save().await.unwrap();
    assert_eq!(read(&ini_path), "[Core]\nDefaultISO = a.iso\n");
}

// describe("IniFile.modify")

#[tokio::test]
async fn keeps_the_changes_of_overlapping_edits() {
    let f = fixture();
    write(&f.ini_path, "[Core]\nDefaultISO = old.iso\n[General]\nISOPaths = 0\n");
    tokio::join!(
        IniFile::modify(&f.ini_path, |mut ini| async move {
            ini.get_or_create_section("General").set("ISOPath0", "E:\\Roms\\Wii");
            ini.save().await.unwrap();
        }),
        IniFile::modify(&f.ini_path, |mut ini| async move {
            ini.get_or_create_section("Core").set("DefaultISO", "new.iso");
            ini.save().await.unwrap();
        }),
    );
    assert_eq!(read(&f.ini_path), "[Core]\nDefaultISO = new.iso\n[General]\nISOPaths = 0\nISOPath0 = E:\\Roms\\Wii\n");
}

#[tokio::test]
async fn runs_the_next_edit_after_one_that_throws() {
    let f = fixture();
    write(&f.ini_path, "[Core]\nA = 1\n");
    let failed = IniFile::modify(&f.ini_path, |_ini| async move { Err::<(), String>("boom".into()) });
    let next = IniFile::modify(&f.ini_path, |ini| async move { ini.get_section("Core").map(|s| s.get("A", "")) });
    let (failed, next) = tokio::join!(failed, next);
    assert_eq!(failed, Err("boom".to_string()));
    assert_eq!(next, Some("1".to_string()));
}

// describe("IniFile.init")

#[tokio::test]
async fn reads_a_missing_file_as_empty() {
    let f = fixture();
    let ini = IniFile::init(&f.ini_path).await;
    assert_eq!(ini.to_text(), "");
}

#[tokio::test]
async fn reads_crlf_files_as_dolphin_writes_them_on_windows_and_saves_them_with_lf() {
    let f = fixture();
    write(&f.ini_path, "[Core]\r\nDefaultISO = E:\\a.iso\r\n[Online]\r\nSaveReplays = True\r\n");
    let ini = IniFile::init(&f.ini_path).await;
    assert_eq!(ini.get_section("Core").map(|s| s.get("DefaultISO", "")), Some("E:\\a.iso".into()));
    assert_eq!(ini.get_section("Online").map(|s| s.get("SaveReplays", "")), Some("True".into()));
    assert!(!ini.repaired);
    ini.save().await.unwrap();
    assert_eq!(read(&f.ini_path), "[Core]\nDefaultISO = E:\\a.iso\n[Online]\nSaveReplays = True\n");
}

#[tokio::test]
async fn skips_a_utf_8_bom() {
    let f = fixture();
    write(&f.ini_path, "\u{FEFF}[Core]\nDefaultISO = a.iso\n");
    let ini = IniFile::init(&f.ini_path).await;
    assert_eq!(ini.get_section("Core").map(|s| s.get("DefaultISO", "")), Some("a.iso".into()));
}

#[tokio::test]
async fn keeps_gecko_code_lines_verbatim() {
    let f = fixture();
    let text = "[Gecko]\n$Code name [Author]\n04000000 00000000\n*note\n\n[Gecko_Enabled]\n$Code name [Author]\n\n";
    write(&f.ini_path, text);
    let ini = IniFile::init(&f.ini_path).await;
    assert!(!ini.repaired);
    assert_eq!(ini.to_text(), text);
}

async fn recovers_the_keys_of_an_interleaved_save(eol: &str) {
    // What the overlapping saves above wrote before the fix: from ReplayMonthlyFolders on,
    // lines lost their newlines and mostly gained a doubled first character.
    let f = fixture();
    write(
        &f.ini_path,
        [
            "[Core]",
            "DefaultISO = E:\\Roms\\Wii\\SSBB_NTSC.iso",
            "[Online]",
            "ReplayDir = C:\\Users\\player\\Documents\\Brawl Online",
            "SaveReplays = True",
            concat!(
                "ReplayMonthlyFolders = True[[Analytics]IID = 0123456789abcdef0123456789abcdef[[NetPlay]",
                "TTraversalChoice = traversal[[SDL_Hints]SSDL_JOYSTICK_HINT_0 = 1SSDL_JOYSTICK_HINT_1 = 1",
                "SSDL_JOYSTICK_HINT_2 = 1SDL_JOYSTICK_HINT_3 = 1"
            ),
            "SDL_JOYSTICK_HINT_4 = 1",
            "",
        ]
        .join(eol),
    );

    let ini = IniFile::init(&f.ini_path).await;
    assert!(ini.repaired);
    // HINT_2 and HINT_3 ran together without a doubled character, so they are dropped
    // (whoever owns them writes them again). HINT_4 stays in the section readers have
    // always put it in.
    assert_eq!(
        ini.to_text(),
        [
            "[Core]",
            "DefaultISO = E:\\Roms\\Wii\\SSBB_NTSC.iso",
            "[Online]",
            "ReplayDir = C:\\Users\\player\\Documents\\Brawl Online",
            "SaveReplays = True",
            "SDL_JOYSTICK_HINT_4 = 1",
            "ReplayMonthlyFolders = True",
            "[Analytics]",
            "ID = 0123456789abcdef0123456789abcdef",
            "[NetPlay]",
            "TraversalChoice = traversal",
            "[SDL_Hints]",
            "SDL_JOYSTICK_HINT_0 = 1",
            "SDL_JOYSTICK_HINT_1 = 1",
            "",
        ]
        .join("\n"),
    );
}

#[tokio::test]
async fn recovers_the_keys_of_an_interleaved_save_lf() {
    recovers_the_keys_of_an_interleaved_save("\n").await;
}

#[tokio::test]
async fn recovers_the_keys_of_an_interleaved_save_crlf() {
    recovers_the_keys_of_an_interleaved_save("\r\n").await;
}

// describe("splitInterleavedLine")

fn split(line: &str) -> Option<Vec<String>> {
    split_interleaved_line(line)
}

fn owned(parts: &[&str]) -> Option<Vec<String>> {
    Some(parts.iter().map(|p| p.to_string()).collect())
}

#[test]
fn leaves_whole_lines_alone() {
    for line in [
        "",
        "[Core]",
        "DefaultISO = E:\\Roms\\Wii\\SSBB.iso",
        "SSAA = True",
        "ReplayDir = C:\\Users\\Jessica\\Documents\\Brawl Online",
        "IndexServer = https://lobby.example/?aa=1&bb=2",
        "$Code name [Author]",
        "# comment [Core]",
        "Device = SDL/0/Controller [One]",
    ] {
        assert_eq!(split(line), None, "{line}");
    }
}

#[test]
fn splits_the_lines_of_the_users_dolphin_ini() {
    assert_eq!(
        split("SSaveReplays = TrueRReplayMonthlyFolders = True[[Analytics]ID = be3ed531"),
        owned(&["SaveReplays = True", "ReplayMonthlyFolders = True", "[Analytics]", "ID = be3ed531"])
    );
    assert_eq!(
        split("TTraversalChoice = traversal[[SDL_Hints]SSDL_JOYSTICK_DIRECTINPUT = 1"),
        owned(&["TraversalChoice = traversal", "[SDL_Hints]", "SDL_JOYSTICK_DIRECTINPUT = 1"])
    );
}

#[test]
fn splits_a_line_that_starts_or_ends_with_a_doubled_header() {
    assert_eq!(split("[[Analytics]IID = abc"), owned(&["[Analytics]", "ID = abc"]));
    assert_eq!(split("A = 1[[Analytics]"), owned(&["A = 1", "[Analytics]"]));
}

#[test]
fn splits_after_the_last_of_a_run_of_equal_characters() {
    assert_eq!(split("Name = BARRReplayDir = x"), owned(&["Name = BAR", "ReplayDir = x"]));
}

#[test]
fn drops_parts_that_ran_together_without_a_doubled_character() {
    assert_eq!(split("AA = 1BB = 2C = 3"), owned(&["A = 1"]));
}

// Golden.

fn describe(ini: &IniFile, want: &Value, what: &str) {
    assert_eq!(ini.to_text(), want["text"].as_str().unwrap(), "{what}: text");
    assert_eq!(ini.repaired, want["repaired"].as_bool().unwrap(), "{what}: repaired");
    for section in want["sections"].as_array().unwrap() {
        let name = section["name"].as_str().unwrap();
        assert_eq!(ini.has_section(name), section["has"].as_bool().unwrap(), "{what}: has [{name}]");
        assert_eq!(ini.get_keys(name), strings(&section["keys"]), "{what}: keys of [{name}]");
        assert_eq!(ini.get_lines(name, false), strings(&section["lines"]), "{what}: lines of [{name}]");
        assert_eq!(ini.get_lines(name, true), strings(&section["linesNoComments"]), "{what}: lines of [{name}] without comments");
    }
}

#[tokio::test]
async fn golden_files_load_save_and_edit_byte_for_byte() {
    let g = golden("ini_file");
    let f = fixture();
    let edits = g["edits"].as_array().unwrap();
    let files = g["files"].as_array().unwrap();
    assert!(files.len() > 150);
    for (n, case) in files.iter().enumerate() {
        let text = case["text"].as_str().unwrap();
        let what = format!("file {n} {text:?}");
        write(&f.ini_path, text);
        let ini = IniFile::init(&f.ini_path).await;
        describe(&ini, &case["loaded"], &what);
        assert_eq!(IniFile::from_text(&f.ini_path, text).to_text(), ini.to_text(), "{what}: from_text");
        ini.save().await.unwrap();
        assert_eq!(read(&f.ini_path), case["saved"].as_str().unwrap(), "{what}: saved");
        assert_eq!(IniFile::init(&f.ini_path).await.to_text(), case["again"].as_str().unwrap(), "{what}: loaded again");

        for (list, want) in edits.iter().zip(case["edited"].as_array().unwrap()) {
            write(&f.ini_path, text);
            let mut e = IniFile::init(&f.ini_path).await;
            let mut results = Vec::new();
            for edit in list.as_array().unwrap() {
                let section = edit["section"].as_str().unwrap();
                results.push(match edit["op"].as_str().unwrap() {
                    "set" => {
                        e.get_or_create_section(section).set(edit["key"].as_str().unwrap(), edit["value"].as_str().unwrap());
                        Value::Null
                    }
                    "deleteKey" => Value::Bool(e.delete_key(section, edit["key"].as_str().unwrap())),
                    "deleteSection" => Value::Bool(e.delete_section(section)),
                    "setLines" => {
                        e.set_lines(section, strings(&edit["lines"]));
                        Value::Null
                    }
                    "getOrCreate" => {
                        e.get_or_create_section(section);
                        Value::Null
                    }
                    other => panic!("{other}"),
                });
            }
            e.save().await.unwrap();
            assert_eq!(Value::Array(results), want["results"], "{what}: {list}");
            assert_eq!(read(&f.ini_path), want["text"].as_str().unwrap(), "{what}: after {list}");
        }
    }
    assert_eq!(list(&f.tmp.str()), vec!["Dolphin.ini"]);
}

fn unhex(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

#[tokio::test]
async fn golden_bytes_that_are_not_utf_8_are_saved_as_node_saves_them() {
    let g = golden("ini_file");
    let f = fixture();
    write(&f.ini_path, unhex(g["lossy"]["hex"].as_str().unwrap()));
    IniFile::init(&f.ini_path).await.save().await.unwrap();
    assert_eq!(std::fs::read(&f.ini_path).unwrap(), unhex(g["lossy"]["savedHex"].as_str().unwrap()));
}

#[test]
fn golden_split_interleaved_line() {
    let g = golden("ini_file");
    let cases = g["split"].as_array().unwrap();
    assert!(cases.len() > 200);
    for case in cases {
        let line = case["line"].as_str().unwrap();
        let want = if case["out"].is_null() { None } else { Some(strings(&case["out"])) };
        assert_eq!(split_interleaved_line(line), want, "{line:?}");
    }
}
