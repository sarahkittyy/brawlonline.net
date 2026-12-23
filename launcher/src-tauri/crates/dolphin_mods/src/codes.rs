//! A room's Gecko and Action Replay codes (docs/design/room-codes.md): the lists the Codes dialog
//! shows (the player's own Dolphin's, the recommended ones, Dolphin's own, the code database's),
//! what a game starts with, and what its room runs. Its two JSON tables (`dolphin_codes.json`,
//! `recommended_codes.json`) are read from `launcher/src/dolphin/mods/` where they are.

use std::sync::OnceLock;

use ppo_common::js::{length, slice, trim};
use serde::Serialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::code_rules::{clash, codes_json, fits_room, is_runnable, normalize_line, split_lines, CodeParts};
use crate::save_import::blocking;
use crate::types::{ModBuildCodes, ModCode, ModCodeKind, ModCodeLists, ModCodeSource, ModOnCode};

const DOLPHIN_CODES_JSON: &str = include_str!("../data/dolphin_codes.json");
const RECOMMENDED_CODES_JSON: &str = include_str!("../data/recommended_codes.json");

fn dolphin_table() -> &'static Map<String, Value> {
    static TABLE: OnceLock<Map<String, Value>> = OnceLock::new();
    TABLE.get_or_init(|| serde_json::from_str(DOLPHIN_CODES_JSON).expect("dolphin_codes.json"))
}

/// `recommended_codes.json`, the default table of [`recommended_codes`].
pub fn recommended_table() -> &'static Value {
    static TABLE: OnceLock<Value> = OnceLock::new();
    TABLE.get_or_init(|| serde_json::from_str(RECOMMENDED_CODES_JSON).expect("recommended_codes.json"))
}

/// The ini files Dolphin reads for a game, in its order (ConfigLoaders::GetGameIniFilenames).
pub fn game_ini_names(game_id: &str, revision: Option<f64>) -> Vec<String> {
    let mut names = if length(game_id) == 6 { vec![slice(game_id, 0, Some(1)), slice(game_id, 0, Some(3))] } else { Vec::new() };
    names.push(game_id.to_owned());
    if let Some(r) = revision {
        names.push(format!("{game_id}r{}", ppo_common::js::number_to_string(r)));
    }
    names
}

/// A code with whether it is on (`ModCode & { enabled: boolean }`), its keys in the page's order
/// (name, kind, lines, enabled, then author and notes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IniCode {
    pub name: String,
    pub kind: ModCodeKind,
    pub lines: Vec<String>,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// A recommended code that is never on with one that patches the same place ([`clash`]).
    #[serde(skip)]
    pub exclusive: bool,
}

impl IniCode {
    /// The code without `enabled` (`plain`).
    pub fn plain(&self) -> ModCode {
        ModCode { name: self.name.clone(), kind: self.kind, lines: self.lines.clone(), author: self.author.clone(), notes: self.notes.clone() }
    }
}

impl CodeParts for IniCode {
    fn name(&self) -> &str {
        &self.name
    }
    fn kind(&self) -> ModCodeKind {
        self.kind
    }
    fn lines(&self) -> &[String] {
        &self.lines
    }
}

/// A game ini's codes; `enabled` / `disabled` are the `$name` lines of [Gecko_Enabled] /
/// [ActionReplay_Enabled] and of the _Disabled ones (`enabledKey`s), as Sets in insertion order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IniCodes {
    pub codes: Vec<IniCode>,
    pub enabled: Vec<String>,
    pub disabled: Vec<String>,
}

/// `ownDolphinCodes`' answer: `IniCodes & { files }`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OwnCodes {
    pub ini: IniCodes,
    pub files: Vec<String>,
}

fn set_add(set: &mut Vec<String>, key: String) {
    if !set.contains(&key) {
        set.push(key);
    }
}

pub fn enabled_key(kind: ModCodeKind, name: &str) -> String {
    format!("{}\u{0000}{name}", kind.as_str())
}

/// `/^([^[]*)(?:\[([^\]]*)\]?)?/`: the text before the first `[`, and what follows it up to a `]`.
fn name_and_author(title: &str) -> (&str, Option<&str>) {
    match title.find('[') {
        None => (title, None),
        Some(open) => {
            let rest = &title[open + 1..];
            let end = rest.find(']').unwrap_or(rest.len());
            (&title[..open], Some(&rest[..end]))
        }
    }
}

/// `/^\[([^\]]+)\]$/`.
fn section_header(line: &str) -> Option<&str> {
    let inner = line.strip_prefix('[')?.strip_suffix(']')?;
    (!inner.is_empty() && !inner.contains(']')).then_some(inner)
}

fn add_note(notes: &mut Option<String>, note: &str) {
    *notes = Some(match notes.as_deref().filter(|n| !n.is_empty()) {
        Some(n) => format!("{n}\n{note}"),
        None => note.to_owned(),
    });
}

/// The codes in a game ini's [Gecko] and [ActionReplay] sections, as Dolphin reads them
/// (GeckoCodeConfig.cpp LoadCodes, ActionReplay.cpp LoadCodes): `$Name [author]` (`+$` on), then
/// lines; `*` lines of a Gecko code are its notes.
pub fn parse_ini_codes(text: &str) -> IniCodes {
    let mut out = IniCodes::default();
    let mut section = String::new();
    let mut code: Option<IniCode> = None;
    fn end(code: &mut Option<IniCode>, out: &mut IniCodes) {
        if let Some(c) = code.take() {
            if !c.lines.is_empty() {
                out.codes.push(c);
            }
        }
    }
    for raw in split_lines(text) {
        let line = trim(raw);
        if let Some(header) = section_header(line) {
            end(&mut code, &mut out);
            section = header.to_owned();
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let kind = if section.starts_with("Gecko") {
            ModCodeKind::Gecko
        } else if section.starts_with("ActionReplay") {
            ModCodeKind::Ar
        } else {
            continue;
        };
        if section.ends_with("_Enabled") || section.ends_with("_Disabled") {
            if let Some(name) = line.strip_prefix('$') {
                let set = if section.ends_with("_Enabled") { &mut out.enabled } else { &mut out.disabled };
                set_add(set, enabled_key(kind, trim(name)));
            }
            continue;
        }
        if section != "Gecko" && section != "ActionReplay" {
            continue;
        }
        if line.starts_with('$') || (kind == ModCodeKind::Gecko && line.starts_with("+$")) {
            end(&mut code, &mut out);
            let on = line.starts_with('+');
            let title = &line[if on { 2 } else { 1 }..];
            // Gecko: "Name [author]" (Dolphin stops the name at '['); an AR code's name is all of it.
            let (name, author) = if kind == ModCodeKind::Gecko { name_and_author(title) } else { (title, None) };
            let author = author.map(trim).filter(|a| !a.is_empty());
            code = Some(IniCode { name: trim(name).to_owned(), kind, lines: Vec::new(), enabled: on, author: author.map(str::to_owned), notes: None, exclusive: false });
            continue;
        }
        let Some(c) = code.as_mut() else { continue };
        if kind == ModCodeKind::Gecko {
            if let Some(note) = line.strip_prefix('*') {
                add_note(&mut c.notes, trim(note));
                continue;
            }
        }
        c.lines.push(normalize_line(line, kind).unwrap_or_else(|| line.to_owned()));
    }
    end(&mut code, &mut out);
    out
}

/// Several inis read as one (Dolphin's game inis are layered: the later's lines after the earlier's).
fn merge_ini(texts: &[&str]) -> IniCodes {
    let mut out = IniCodes::default();
    for text in texts {
        let one = parse_ini_codes(text);
        out.codes.extend(one.codes);
        for k in one.enabled {
            set_add(&mut out.enabled, k);
        }
        for k in one.disabled {
            set_add(&mut out.disabled, k);
        }
    }
    out
}

/// Dolphin's own codes for the game (dolphin_codes.json), with the ones Dolphin turns on itself.
pub fn dolphin_codes(game_id: &str, revision: Option<f64>) -> IniCodes {
    let table = dolphin_table();
    let texts: Vec<&str> = game_ini_names(game_id, revision)
        .iter()
        .filter_map(|n| table.get(n).and_then(Value::as_str).filter(|t| !t.is_empty()))
        .collect();
    merge_ini(&texts)
}

/// A JSON value as JavaScript's truthiness sees it.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// Brawl Online's recommended codes for the game (`table`: normally
/// recommended_codes.json, [`recommended_table`]), by its exact ID and its ID with the
/// disc's revision (`GALE01r2`), each with whether a game starts with it on.
pub fn recommended_codes(game_id: &str, revision: Option<f64>, table: &Value) -> Vec<IniCode> {
    let mut keys = vec![game_id.to_owned()];
    keys.extend(revision.map(|r| format!("{game_id}r{r}")));
    keys.iter()
        .filter_map(|k| table.get(k).and_then(Value::as_array))
        .flatten()
        .map(|c| IniCode {
            name: c["name"].as_str().unwrap_or_default().to_owned(),
            kind: if c["kind"] == "ar" { ModCodeKind::Ar } else { ModCodeKind::Gecko },
            lines: c["lines"].as_array().map(|l| l.iter().map(|x| x.as_str().unwrap_or_default().to_owned()).collect()).unwrap_or_default(),
            enabled: c["on"] == Value::Bool(true),
            author: if truthy(&c["author"]) { c["author"].as_str().map(str::to_owned) } else { None },
            notes: if truthy(&c["notes"]) { c["notes"].as_str().map(str::to_owned) } else { None },
            exclusive: c["exclusive"] == Value::Bool(true),
        })
        .collect()
}

/// Which recommended codes are on by default (`None`: none): a launcher whose on ones differ in a
/// name or a line has another key.
pub fn recommended_key(recommended: &[IniCode]) -> Option<String> {
    let on: Vec<&IniCode> = recommended.iter().filter(|c| c.enabled).collect();
    if on.is_empty() {
        return None;
    }
    let json = codes_json(on.iter().map(|c| (c.name.as_str(), c.kind, c.lines.as_slice())));
    Some(crate::hash::hex(&Sha256::digest(json.as_bytes()))[..16].to_owned())
}

/// The game's codes in the player's Dolphin User folders (`GameSettings/<id>.ini` and the like),
/// and the files they came from. A folder that is not there is skipped.
pub async fn own_dolphin_codes(folders: Vec<String>, game_id: &str, revision: Option<f64>) -> OwnCodes {
    let g = game_id.to_owned();
    blocking(move || own_dolphin_codes_sync(&folders, &g, revision)).await
}

pub fn own_dolphin_codes_sync(folders: &[String], game_id: &str, revision: Option<f64>) -> OwnCodes {
    let mut texts: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for folder in folders {
        for name in game_ini_names(game_id, revision) {
            let file = ppo_common::node_path::join(&[folder, "GameSettings", &format!("{name}.ini")]);
            let Ok(bytes) = std::fs::read(&file) else { continue };
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let parsed = parse_ini_codes(&text);
            if !parsed.codes.is_empty() || !parsed.enabled.is_empty() {
                texts.push(text);
                files.push(file);
            }
        }
    }
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    OwnCodes { ini: merge_ini(&refs), files }
}

/// `/^version\b/i` (ASCII letters folded: no `u` flag).
fn is_version_line(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() >= 7 && b[..7].eq_ignore_ascii_case(b"version") && !b.get(7).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

/// The code database's text for a game (codes.rc24.xyz/txt.php, geckocodes.org's format), as
/// Dolphin reads it (GeckoCodeConfig.cpp DownloadCodes): a header of 3 lines, then codes apart by a
/// blank line: "Name [author]", the lines, then notes. All are Gecko codes.
pub fn parse_database_codes(text: &str) -> Vec<ModCode> {
    let lines: Vec<&str> = split_lines(text).into_iter().skip(3).collect();
    let mut codes: Vec<ModCode> = Vec::new();
    let mut code: Option<ModCode> = None;
    let mut state = 0;
    // A game with codes for several of its versions (Melee 1.0, 1.1, 1.02) has a "Version 1.1" line
    // alone before each version's codes: their notes say it.
    let mut version: Option<String> = None;
    let end = |code: &mut Option<ModCode>, state: &mut i32, version: &mut Option<String>, codes: &mut Vec<ModCode>| {
        if let Some(mut c) = code.take() {
            if !c.lines.is_empty() {
                if let Some(v) = version.as_deref().filter(|v| !v.is_empty()) {
                    c.notes = Some(match c.notes.as_deref().filter(|n| !n.is_empty()) {
                        Some(n) => format!("{v}\n{n}"),
                        None => v.to_owned(),
                    });
                }
                codes.push(c);
            } else if *state == 1 && is_version_line(&c.name) {
                *version = Some(c.name.clone());
            }
        }
        *state = 0;
    };
    for raw in lines {
        let line = trim(raw);
        if line.is_empty() {
            end(&mut code, &mut state, &mut version, &mut codes);
            continue;
        }
        if state == 0 {
            let (name, author) = name_and_author(line);
            let name = trim(name);
            let author = author.map(trim).filter(|a| !a.is_empty());
            code = Some(ModCode {
                name: if name.is_empty() { line.to_owned() } else { name.to_owned() },
                kind: ModCodeKind::Gecko,
                lines: Vec::new(),
                author: author.map(str::to_owned),
                notes: None,
            });
            state = 1;
            continue;
        }
        let c = code.as_mut().expect("a code after its name");
        let pieces: Vec<&str> = split_white_space(line);
        if state == 1 && pieces.len() >= 2 && length(pieces[0]) == 8 && length(pieces[1]) == 8 {
            let pair = format!("{} {}", pieces[0], pieces[1]);
            c.lines.push(normalize_line(&pair, ModCodeKind::Gecko).unwrap_or(pair));
            continue;
        }
        state = 2;
        add_note(&mut c.notes, line);
    }
    end(&mut code, &mut state, &mut version, &mut codes);
    codes
}

/// `line.split(/\s+/)` of a trimmed line.
fn split_white_space(line: &str) -> Vec<&str> {
    line.split(ppo_common::js::is_white_space).filter(|p| !p.is_empty()).collect()
}

fn same_code<A: CodeParts, B: CodeParts>(a: &A, b: &B) -> bool {
    a.kind() == b.kind() && a.name() == b.name() && a.lines().join("\n") == b.lines().join("\n")
}

/// The dialog's lists: a code shows once, in the first list that has it (Yours, Your Dolphin,
/// Dolphin, the database). (`recommended`: none when there are no recommended codes.)
pub fn code_lists(own: &OwnCodes, dolphin: &IniCodes, yours: &[ModCode], recommended: &[IniCode]) -> ModCodeLists {
    let mut own_codes: Vec<ModCode> = Vec::new();
    for c in own.ini.codes.iter().map(IniCode::plain) {
        if !yours.iter().any(|y| same_code(y, &c)) && !own_codes.iter().any(|o| same_code(o, &c)) {
            own_codes.push(c);
        }
    }
    let mut recommended_list: Vec<ModCode> = Vec::new();
    for c in recommended.iter().map(IniCode::plain) {
        if !yours.iter().chain(&own_codes).chain(&recommended_list).any(|o| same_code(o, &c)) {
            recommended_list.push(c);
        }
    }
    let mut dolphin_list: Vec<ModCode> = Vec::new();
    for c in dolphin.codes.iter().map(IniCode::plain) {
        if !yours.iter().chain(&own_codes).chain(&recommended_list).chain(&dolphin_list).any(|o| same_code(o, &c)) {
            dolphin_list.push(c);
        }
    }
    let exclusive = recommended.iter().filter(|c| c.exclusive).map(|c| c.name.clone()).collect();
    ModCodeLists { own: own_codes, own_files: own.files.clone(), recommended: recommended_list, dolphin: dolphin_list, exclusive }
}

fn on_code(code: ModCode, source: ModCodeSource) -> ModOnCode {
    ModOnCode { name: code.name, kind: code.kind, lines: code.lines, author: code.author, notes: code.notes, source }
}

/// Whether a recommended code can come on beside these: not when it is there already, nor when it is
/// exclusive and one of them patches the same place.
fn can_come_on(c: &IniCode, on: &[ModOnCode]) -> bool {
    is_runnable(c.kind, &c.lines) && !on.iter().any(|o| same_code(o, c) || (c.exclusive && clash(o, c)))
}

/// The codes a game starts with: the ones on in the player's own Dolphin (Dolphin's rule: a code
/// is on when its ini says `+$`, its name is in an _Enabled list, or Dolphin turns it on itself and
/// no _Disabled list names it), and the recommended ones on by default.
pub fn starting_codes(own: &IniCodes, dolphin: &IniCodes, recommended: &[IniCode]) -> ModBuildCodes {
    let mut on: Vec<ModOnCode> = Vec::new();
    let is_on = |c: &IniCode, default_on: bool| {
        let key = enabled_key(c.kind, &c.name);
        c.enabled || own.enabled.contains(&key) || (default_on && !own.disabled.contains(&key))
    };
    let add = |on: &mut Vec<ModOnCode>, c: &IniCode, source: ModCodeSource| {
        let code = c.plain();
        if is_runnable(code.kind, &code.lines) && !on.iter().any(|o| same_code(o, &code)) {
            on.push(on_code(code, source));
        }
    };
    for c in &own.codes {
        if is_on(c, false) {
            add(&mut on, c, ModCodeSource::Own);
        }
    }
    for c in recommended {
        if c.enabled {
            add(&mut on, c, ModCodeSource::Recommended);
        }
    }
    for c in &dolphin.codes {
        // The player's own copy of one of Dolphin's codes (by its name) stands for it.
        let own_copy = on.iter().any(|o| o.kind == c.kind && o.name == c.name);
        if !own_copy && is_on(c, dolphin.enabled.contains(&enabled_key(c.kind, &c.name))) {
            add(&mut on, c, ModCodeSource::Dolphin);
        }
    }
    // The player's own choice stays on: an exclusive recommended code gives way to it.
    for c in recommended.iter().filter(|c| c.exclusive) {
        if on.iter().any(|o| o.source != ModCodeSource::Recommended && clash(o, c)) {
            on.retain(|o| o.source != ModCodeSource::Recommended || !same_code(o, c));
        }
    }
    ModBuildCodes { on: fit_room(on), yours: Vec::new(), changed: Some(false), recommended: recommended_key(recommended) }
}

/// A game's codes with this launcher's recommended codes, when the player never changed them (and
/// when it is not known whether they did, only if none are on and they added none): the recommended
/// ones on before go, the ones on by default now come on. `None` when nothing changes (the
/// caller then keeps what it has).
pub fn update_recommended(codes: &ModBuildCodes, recommended: &[IniCode]) -> Option<ModBuildCodes> {
    let key = recommended_key(recommended);
    if codes.changed == Some(true) || codes.recommended == key {
        return None;
    }
    if codes.changed.is_none() && (!codes.on.is_empty() || !codes.yours.is_empty()) {
        return None;
    }
    let mut on: Vec<ModOnCode> = codes.on.iter().filter(|c| c.source != ModCodeSource::Recommended).cloned().collect();
    for c in recommended {
        if c.enabled && can_come_on(c, &on) {
            on.push(on_code(c.plain(), ModCodeSource::Recommended));
        }
    }
    Some(ModBuildCodes { on: fit_room(on), yours: codes.yours.clone(), changed: Some(false), recommended: key })
}

/// The first of these codes that fit a room, in order.
fn fit_room<T: CodeParts + Clone>(codes: Vec<T>) -> Vec<T> {
    let mut out: Vec<T> = Vec::new();
    for c in codes {
        out.push(c);
        if !fits_room(&out) {
            out.pop();
        }
    }
    out
}

fn clean(c: &ModCode) -> ModCode {
    let name: String = c.name.chars().filter(|&ch| ch >= ' ' && ch != '\u{7f}').collect();
    ModCode {
        name: slice(trim(&name), 0, Some(128)),
        kind: if c.kind == ModCodeKind::Ar { ModCodeKind::Ar } else { ModCodeKind::Gecko },
        lines: c.lines.iter().map(|l| normalize_line(l, c.kind).unwrap_or_else(|| trim(l).to_owned())).collect(),
        author: c.author.clone().filter(|a| !a.is_empty()),
        notes: c.notes.clone().filter(|n| !n.is_empty()),
    }
}

/// A game's codes as the player changed them, checked: the on ones runnable, within the room's
/// limits, the player's own with clean names.
pub fn clean_codes(codes: &ModBuildCodes) -> ModBuildCodes {
    let yours: Vec<ModCode> = codes.yours.iter().map(clean).filter(|c| !c.name.is_empty() && is_runnable(c.kind, &c.lines)).collect();
    let on: Vec<ModOnCode> = codes
        .on
        .iter()
        .map(|c| on_code(clean(&c.code()), c.source))
        .filter(|c| !c.name.is_empty() && is_runnable(c.kind, &c.lines))
        .collect();
    ModBuildCodes { on: fit_room(on), yours, changed: None, recommended: None }
}
