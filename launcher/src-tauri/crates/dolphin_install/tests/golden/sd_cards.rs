//! sd_cards.json (the SD cards and the in-place cards, recorded): the same steps on the same
//! cards, with the same clock, must leave the recorded bytes, answers, errors, log lines and
//! progress calls.

use crate::support::{join, TempDir};
use crate::{golden, whole_numbers};
use ppo_brawl_assets::testing::fat_image::{build_fat, make_empty_fat32_image, pattern, BuildFat, EmptyFat32, Node};
use ppo_dolphin_install::disk_space::FreeBytes;
use ppo_dolphin_install::error::ErrorKind;
use ppo_dolphin_install::paths::PluginLocation;
use ppo_dolphin_install::sd_card::*;
use ppo_dolphin_install::sd_card_in_place::*;
use ppo_dolphin_install::{clock, BoxFuture, InstallError, InstallResult};
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

type Log = Arc<Mutex<Vec<String>>>;

struct Ctx {
    root: TempDir,
    steps: Vec<Value>,
}

impl Ctx {
    fn s(&self) -> String {
        self.root.str()
    }

    fn masked(&self, text: &str) -> String {
        let escaped = serde_json::to_string(&self.s()).unwrap();
        text.replace(&self.s(), "<root>")
            .replace(&self.s().to_uppercase(), "<ROOT>")
            .replace(&escaped[1..escaped.len() - 1], "<root>")
    }

    fn masked_value(&self, v: Value) -> Value {
        match v {
            Value::String(s) => Value::String(self.masked(&s)),
            Value::Array(a) => Value::Array(a.into_iter().map(|x| self.masked_value(x)).collect()),
            Value::Object(o) => Value::Object(o.into_iter().map(|(k, x)| (k, self.masked_value(x))).collect()),
            other => other,
        }
    }

    fn at(&self, rel: &str) -> String {
        let mut parts = vec![self.s()];
        parts.extend(rel.split('/').map(str::to_owned));
        let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
        join(&refs)
    }

    fn tree(&self, dir: &str) -> Value {
        if !std::path::Path::new(dir).exists() {
            return Value::Null;
        }
        let mut out = Vec::new();
        self.walk(dir, "", &mut out);
        Value::Array(out)
    }

    fn walk(&self, at: &str, rel: &str, out: &mut Vec<Value>) {
        let mut names: Vec<String> = std::fs::read_dir(at).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort_by(|a, b| ppo_common::js::compare(a, b));
        for name in names {
            let p = join(&[at, &name]);
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if std::fs::metadata(&p).unwrap().is_dir() {
                out.push(json!({ "path": r, "kind": "dir" }));
                self.walk(&p, &r, out);
            } else {
                let data = std::fs::read(&p).unwrap();
                out.push(if name.ends_with(".json") {
                    json!({ "path": r, "kind": "file", "text": self.masked(&String::from_utf8_lossy(&data)) })
                } else {
                    json!({ "path": r, "kind": "file", "size": data.len(), "sha256": sha256(&data) })
                });
            }
        }
    }

    fn text_of(&self, file: &str) -> Value {
        match std::fs::read(file) {
            Ok(data) => json!(self.masked(&String::from_utf8_lossy(&data))),
            Err(_) => Value::Null,
        }
    }

    fn error_of(&self, err: &InstallError) -> Value {
        let class = match err.kind {
            ErrorKind::DiskSpace => "DiskSpaceError",
            ErrorKind::SdCard => "SdCardError",
            ErrorKind::SdCardInUse => "SdCardInUseError",
            ErrorKind::Fat => "FatError",
            _ => "Error",
        };
        let drive = format!(" {}", &self.s()[..2]);
        let message = self.masked(&err.message).replace(&drive, " <drive>");
        json!({ "class": class, "message": message, "code": err.code })
    }

    /// The recording's `step`: the answer or error, the log lines and progress calls, then `look`'s fields.
    fn push(&mut self, name: &str, result: InstallResult<Value>, logs: &Log, progress: &Arc<Mutex<Vec<Value>>>, look: Map<String, Value>) {
        let mut step = Map::new();
        step.insert("name".into(), json!(name));
        match result {
            Ok(value) => {
                let value = self.masked_value(value);
                step.insert("result".into(), value);
            }
            Err(err) => {
                step.insert("error".into(), self.error_of(&err));
            }
        }
        let lines: Vec<String> = logs.lock().unwrap().iter().map(|l| self.masked(l)).collect();
        step.insert("logs".into(), json!(lines));
        step.insert("progress".into(), Value::Array(progress.lock().unwrap().clone()));
        let mut look = look;
        step.append(&mut look);
        self.steps.push(Value::Object(step));
    }

    fn compare(&self) {
    let expected = golden("sd_cards.json");
        let expected = expected["steps"].as_array().unwrap();
        for (i, want) in expected.iter().enumerate().filter(|(_, w)| !crate::windows_answer(w)) {
            let got = self.steps.get(i).unwrap_or_else(|| panic!("no step {}", want["name"]));
            // The case rules of Windows' file system: "patchImage: protected" names the card in capitals,
            // which is the card on Windows (and macOS) and another path on Linux, so there the file is
            // written and the card of the next two steps is not the golden file's (packaging/linux/README.md).
            let after_protected = ["patchImage: a bad name", "patchImage: too large"].iter().any(|n| want["name"] == *n);
            if cfg!(target_os = "linux") && after_protected && whole_numbers(got.clone()) != whole_numbers(want.clone()) {
                eprintln!("not compared on this system (Windows' answer): {}", want["name"]);
                continue;
            }
            ppo_common::assert_json_eq!(whole_numbers(got.clone()), whole_numbers(want.clone()), "step {}", want["name"]);
        }
        assert_eq!(self.steps.len(), expected.len());
    }
}

fn logs() -> (Log, Arc<Mutex<Vec<Value>>>) {
    (Arc::default(), Arc::default())
}

fn sink(logs: &Log) -> impl Fn(String) + Send + Sync + 'static {
    let l = logs.clone();
    move |m| l.lock().unwrap().push(m)
}

/// The recording's `writeOnCard`: the writer, its entries stamped with the fixed clock.
fn write_on_card(image: &str, sd_path: &str, data: &[u8]) {
    let mut vol = clock::open_writable(image).unwrap();
    vol.write_file(sd_path, data).unwrap();
    vol.flush().unwrap();
    vol.close().unwrap();
}

fn set_mtime(file: &str, seconds: u64) {
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    let f = std::fs::File::options().write(true).open(file).unwrap();
    f.set_times(std::fs::FileTimes::new().set_accessed(time).set_modified(time)).unwrap();
}

fn plugin(seed: u32, size: usize) -> PluginBinary {
    let data = pattern(size, seed);
    PluginBinary { sha256: sha256(&data), data, source: format!("plugin-{seed}.rel") }
}

fn file(sd_path: &str, data: Vec<u8>) -> SdFile {
    SdFile { sd_path: sd_path.to_owned(), data }
}

const SOURCE_TIME: u64 = 1_790_000_000;
const REPLAYS: [&str; 4] = ["rp_260101_1200_00.bin", "rp_251231_2359_58.bin", "RP_260102_0000_02.BIN", "rp_260101_1200_0.bin"];

struct Cards {
    plain: String,
    names: String,
    full: String,
    fat16: String,
    wide: String,
    garbage: String,
}

fn make_cards(c: &Ctx) -> Cards {
    let cards = c.at("cards");
    std::fs::create_dir_all(&cards).unwrap();
    let plain = join(&[&cards, "plain.raw"]);
    make_empty_fat32_image(&plain, EmptyFat32::default()).unwrap();
    write_on_card(&plain, "/Project+/pf/plugins/other.rel", &pattern(5000, 7));
    write_on_card(&plain, "/Project+/codes/netplay.gct", &pattern(1200, 8));
    write_on_card(&plain, "/Project+/pf/fighter/mario/FitMario.pac", &pattern(700, 9));
    write_on_card(&plain, "/Project+/pf/fighter/empty/.keep", &[]);
    for (i, r) in REPLAYS.iter().enumerate() {
        write_on_card(&plain, &format!("/Project+/rp/{r}"), &pattern(3000, 20 + i as u32));
    }
    let names = join(&[&cards, "names.raw"]);
    let tree = vec![
        Node::dir(
            "Project+",
            vec![
                Node::dir(
                    "pf",
                    vec![
                        Node::dir("plugins", vec![Node::file("Pokémon Trainer.rel", pattern(900, 3))]),
                        Node::dir(
                            "fighter",
                            vec![
                                Node::dir("pikachu", vec![Node::file("FitPikachu00.pac", pattern(2000, 4)).fragment()]),
                                Node::dir("日本語", vec![Node::file("ファイル.txt", pattern(100, 5))]),
                            ],
                        ),
                    ],
                ),
                Node::dir("codes", vec![Node::file("netplay.gct", pattern(800, 6)).lower_case()]),
                Node::dir("rp", vec![Node::file("rp_250101_0101_01.bin", pattern(1500, 10))]),
            ],
        ),
        Node::file("a file with a rather long name.bin", pattern(1300, 11)),
        Node::file("GONE.TXT", pattern(10, 12)).deleted(),
    ];
    std::fs::write(&names, build_fat(&BuildFat { fat: 32, partitioned: false, tree })).unwrap();
    let full = join(&[&cards, "full.raw"]);
    let tree = vec![
        Node::file("big.bin", pattern(512 * 60000, 13)),
        Node::dir(
            "Project+",
            vec![
                Node::dir("rp", REPLAYS.iter().enumerate().map(|(i, r)| Node::file(r, pattern(512 * 1000, 30 + i as u32))).collect()),
                Node::dir("pf", vec![Node::dir("plugins", vec![Node::file("other.rel", pattern(600, 14))])]),
            ],
        ),
    ];
    std::fs::write(&full, build_fat(&BuildFat { fat: 32, partitioned: true, tree })).unwrap();
    let fat16 = join(&[&cards, "fat16.raw"]);
    std::fs::write(&fat16, build_fat(&BuildFat { fat: 16, partitioned: false, tree: vec![Node::dir("Project+", vec![])] })).unwrap();
    let wide = join(&[&cards, "wide.raw"]);
    make_empty_fat32_image(&wide, EmptyFat32 { partitioned: true, clusters: 70000, sectors_per_cluster: 8 }).unwrap();
    write_on_card(&wide, "/Project+/codes/netplay.gct", &pattern(4100, 15));
    let garbage = join(&[&cards, "garbage.raw"]);
    std::fs::write(&garbage, pattern(4096, 16)).unwrap();
    for card in [&plain, &names, &full, &fat16, &wide, &garbage] {
        set_mtime(card, SOURCE_TIME);
    }
    Cards { plain, names, full, fat16, wide, garbage }
}

/// A case of the recording's `makeCase`.
struct Case {
    dir: String,
    source: String,
    template: String,
    out: String,
    image: String,
}

fn make_case(c: &Ctx, id: &str, card: &str) -> Case {
    let dir = c.at(&format!("install/{id}"));
    let source = join(&[&dir, "User", "Wii", "sd.raw"]);
    let template = join(&[&dir, "template-user"]);
    let out = join(&[&dir, "userData", "netplay", "pponline-sd"]);
    std::fs::create_dir_all(join(&[&dir, "User", "Wii"])).unwrap();
    std::fs::create_dir_all(&template).unwrap();
    std::fs::copy(card, &source).unwrap();
    set_mtime(&source, SOURCE_TIME);
    let image = join(&[&out, "sd.raw"]);
    Case { dir, source, template, out, image }
}

fn case_look(c: &Ctx, out: &str) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("tree".into(), c.tree(out));
    m.insert("manifestText".into(), c.text_of(&join(&[out, "manifest.json"])));
    m
}

enum Variant {
    Writes(&'static str),
    NotCalled,
    Fails,
}

#[derive(Default)]
struct Run<'a> {
    plugin: Option<&'a PluginBinary>,
    files: Vec<SdFile>,
    sd_path: Option<&'a str>,
    in_use: bool,
    output_dir: Option<String>,
    source: Option<String>,
    small: bool,
    clone: bool,
    variant: Option<Variant>,
    prune: Option<PruneSizes>,
}

async fn run(c: &mut Ctx, case: &Case, p1: &PluginBinary, name: &str, extra: Run<'_>) {
    let (logs, progress) = logs();
    let log = sink(&logs);
    let pr = progress.clone();
    let protected = vec![case.template.clone()];
    let roomy: &FreeBytes = &|_: &str| -> BoxFuture<'static, Option<f64>> { Box::pin(async { Some(100.0 * 1024.0 * 1024.0 * 1024.0) }) };
    let small: &FreeBytes = &|_: &str| -> BoxFuture<'static, Option<f64>> { Box::pin(async { Some(1024.0 * 1024.0) }) };
    let output_dir = extra.output_dir.clone().unwrap_or_else(|| case.out.clone());
    let source = extra.source.clone().unwrap_or_else(|| case.source.clone());
    let mut opts = SdInstallOptions::new(&source, &output_dir, extra.plugin.unwrap_or(p1));
    opts.protected_paths = &protected;
    opts.free_bytes = Some(if extra.small { small } else { roomy });
    opts.log = Some(&log);
    opts.on_progress = Some(Box::new(move |d, t| {
        pr.lock().unwrap().push(json!([d, t]));
        Ok(())
    }));
    opts.sd_path = extra.sd_path;
    opts.in_use = extra.in_use;
    opts.files = &extra.files;
    opts.prune = extra.prune;
    if extra.clone {
        opts.clone = Some(Box::new(|src, dst| {
            let (src, dst) = (src.to_owned(), dst.to_owned());
            Box::pin(async move {
                std::fs::copy(src, dst).unwrap();
                Ok(())
            })
        }));
    }
    opts.variant = extra.variant.map(|v| match v {
        Variant::Writes(id) => SdVariant {
            id: id.into(),
            apply: Box::new(|img: String| -> BoxFuture<'_, InstallResult<()>> {
                Box::pin(async move {
                    write_on_card(&img, "/Project+/variant.txt", &pattern(77, 53));
                    Ok(())
                })
            }),
        },
        Variant::NotCalled => SdVariant {
            id: "pplus-2.29".into(),
            apply: Box::new(|_| -> BoxFuture<'_, InstallResult<()>> { Box::pin(async { Err(InstallError::new("not called")) }) }),
        },
        Variant::Fails => SdVariant {
            id: "pplus-3.0".into(),
            apply: Box::new(|_| -> BoxFuture<'_, InstallResult<()>> { Box::pin(async { Err(InstallError::new("the variant failed")) }) }),
        },
    });
    let result = install_plugin_on_sd_card(opts)
        .await
        .map(|r| json!({ "image": r.image, "manifest": r.manifest, "action": r.action.as_str() }));
    let look = case_look(c, &case.out);
    c.push(name, result, &logs, &progress, look);
}

/// A step with no progress and no look.
fn plain_step(c: &mut Ctx, name: &str, result: InstallResult<Value>, logs: &Log) {
    let (_, progress) = self::logs();
    c.push(name, result, logs, &progress, Map::new());
}

fn card_tree(c: &Ctx, card: &str) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("tree".into(), c.tree(&ppo_dolphin_base::node_path::dirname(card)));
    m
}

/// A card of the recording's `place`.
struct Place {
    dir: String,
    image: String,
}

fn place(c: &Ctx, id: &str, card: &str) -> Place {
    let dir = c.at(&format!("inplace/{id}"));
    std::fs::create_dir_all(&dir).unwrap();
    let image = join(&[&dir, "sd.raw"]);
    std::fs::copy(card, &image).unwrap();
    Place { dir, image }
}

fn place_look(c: &Ctx, p: &Place) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("tree".into(), c.tree(&p.dir));
    m.insert("stateText".into(), c.text_of(&join(&[&p.dir, "sd.raw.online", "state.json"])));
    m
}

async fn prepare(c: &mut Ctx, p: &Place, name: &str, files: &[SdFile], in_use: bool, prune: InPlacePrune) {
    let (logs, progress) = logs();
    let log = sink(&logs);
    let result = prepare_card_in_place(InPlaceOptions { in_use, log: Some(&log), prune, ..InPlaceOptions::new(&p.image, files) })
        .await
        .map(|r| json!({ "image": r.image, "action": r.action.as_str() }));
    let look = place_look(c, p);
    c.push(name, result, &logs, &progress, look);
}

fn state_json(state: Option<InPlaceState>) -> Value {
    state.map(|s| serde_json::to_value(s).unwrap()).unwrap_or(Value::Null)
}

#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn sd_cards_as_recorded() {
    let expected = golden("sd_cards.json");
    let _clock = crate::CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    clock::fix_for_tests(Some(expected["clock"].as_i64().unwrap()));
    let mut c = Ctx { root: TempDir::new("sd-cards-"), steps: Vec::new() };
    let cards = make_cards(&c);
    let mut first = Map::new();
    first.insert("name".into(), json!("cards"));
    first.insert("cards".into(), c.tree(&c.at("cards")));
    c.steps.push(Value::Object(first));

    // ------------------------------------------------------------ sd_card
    let p1 = plugin(1, 18_000);
    let p2 = plugin(2, 40_000);
    let a = make_case(&c, "a", &cards.plain);
    run(&mut c, &a, &p1, "install: fresh copy", Run::default()).await;
    run(&mut c, &a, &p1, "install: unchanged", Run::default()).await;
    run(&mut c, &a, &p1, "install: another plugin", Run { plugin: Some(&p2), ..Run::default() }).await;
    write_on_card(&a.image, "/Project+/pf/plugins/PPOnline.rel", &pattern(100, 99));
    run(&mut c, &a, &p1, "install: the plugin on the copy changed", Run { plugin: Some(&p2), ..Run::default() }).await;
    let netplay = file("/Project+/codes/netplay.gct", pattern(2222, 50));
    let extra = file("/Project+/codes/Ünïcode extra file.gct", pattern(333, 51));
    let both = || vec![netplay.clone(), extra.clone()];
    run(&mut c, &a, &p1, "install: with files", Run { plugin: Some(&p2), files: both(), ..Run::default() }).await;
    run(&mut c, &a, &p1, "install: files unchanged", Run { plugin: Some(&p2), files: both(), ..Run::default() }).await;
    write_on_card(&a.image, &extra.sd_path, &pattern(10, 52));
    run(&mut c, &a, &p1, "install: a file on the copy changed", Run { plugin: Some(&p2), files: both(), ..Run::default() }).await;
    run(&mut c, &a, &p1, "install: files dropped", Run { plugin: Some(&p2), ..Run::default() }).await;
    let other = "/Project+/pf/plugins/Other Name.rel";
    run(&mut c, &a, &p1, "install: another plugin path", Run { plugin: Some(&p2), sd_path: Some(other), ..Run::default() }).await;
    run(&mut c, &a, &p1, "in use: up to date", Run { plugin: Some(&p2), sd_path: Some(other), in_use: true, ..Run::default() }).await;
    run(&mut c, &a, &p1, "in use: plugin changed", Run { in_use: true, ..Run::default() }).await;
    run(
        &mut c,
        &a,
        &p1,
        "in use: files changed",
        Run { plugin: Some(&p2), sd_path: Some(other), files: vec![netplay.clone()], in_use: true, ..Run::default() },
    )
    .await;
    set_mtime(&a.source, SOURCE_TIME + 60);
    run(&mut c, &a, &p1, "in use: the source card changed", Run { in_use: true, ..Run::default() }).await;
    run(&mut c, &a, &p1, "install: the source card changed", Run::default()).await;
    let len = std::fs::metadata(&a.image).unwrap().len();
    std::fs::File::options().write(true).open(&a.image).unwrap().set_len(len - 512).unwrap();
    run(&mut c, &a, &p1, "install: the copy is short", Run::default()).await;
    run(&mut c, &a, &p1, "install: a variant", Run { variant: Some(Variant::Writes("pplus-2.29")), ..Run::default() }).await;
    run(&mut c, &a, &p1, "install: the variant again", Run { variant: Some(Variant::NotCalled), ..Run::default() }).await;
    run(&mut c, &a, &p1, "install: a variant that fails", Run { variant: Some(Variant::Fails), ..Run::default() }).await;
    std::fs::write(join(&[&a.out, "manifest.json"]), "{ not json").unwrap();
    run(&mut c, &a, &p1, "install: an unreadable manifest", Run::default()).await;
    run(&mut c, &a, &p1, "install: in use, no copy", Run { in_use: true, output_dir: Some(join(&[&a.dir, "elsewhere"])), ..Run::default() }).await;
    run(&mut c, &a, &p1, "install: no room", Run { output_dir: Some(join(&[&a.dir, "small"])), small: true, ..Run::default() }).await;
    run(&mut c, &a, &p1, "install: a clone", Run { output_dir: Some(join(&[&a.dir, "cloned"])), clone: true, ..Run::default() }).await;
    run(&mut c, &a, &p1, "install: inside the template", Run { output_dir: Some(join(&[&a.template, "copy"])), ..Run::default() }).await;
    let wii = ppo_dolphin_base::node_path::dirname(&a.source);
    run(&mut c, &a, &p1, "install: the copy is the source", Run { output_dir: Some(wii), ..Run::default() }).await;
    run(&mut c, &a, &p1, "install: no source card", Run { source: Some(join(&[&a.dir, "missing.raw"])), ..Run::default() }).await;

    let b = make_case(&c, "b", &cards.names);
    run(&mut c, &b, &p1, "names: fresh copy", Run::default()).await;
    let files = vec![file("/Project+/pf/fighter/日本語/ファイル.txt", pattern(4321, 54))];
    run(&mut c, &b, &p1, "names: with files", Run { files, ..Run::default() }).await;
    run(&mut c, &b, &p1, "names: files dropped", Run::default()).await;

    let f = make_case(&c, "f", &cards.full);
    let sizes = |low: f64, target: f64| Some(PruneSizes { low_free_bytes: low, target_free_bytes: target });
    run(&mut c, &f, &p1, "full: fresh copy, replays pruned", Run { prune: sizes(2_000_000.0, 1_100_000.0), ..Run::default() }).await;
    let p3 = plugin(3, 3_000_000);
    run(&mut c, &f, &p1, "full: a plugin too large", Run { plugin: Some(&p3), ..Run::default() }).await;
    let p4 = plugin(4, 600_000);
    run(&mut c, &f, &p1, "full: pruned to nothing", Run { plugin: Some(&p4), prune: sizes(10_000_000.0, 20_000_000.0), ..Run::default() }).await;

    let s16 = make_case(&c, "s16", &cards.fat16);
    run(&mut c, &s16, &p1, "fat16: not FAT32", Run::default()).await;
    let w = make_case(&c, "w", &cards.wide);
    run(&mut c, &w, &p1, "wide: fresh copy", Run { files: vec![netplay.clone()], ..Run::default() }).await;
    let g = make_case(&c, "g", &cards.garbage);
    run(&mut c, &g, &p1, "garbage: not a card", Run::default()).await;

    // loadPlugin
    let loc = c.at("plugin");
    std::fs::create_dir_all(&loc).unwrap();
    let binary = join(&[&loc, "PPOnline.rel"]);
    std::fs::write(&binary, &p1.data).unwrap();
    let manifests: [(&str, Option<String>); 6] = [
        ("no manifest", None),
        ("good", Some(json!({ "sha256": p1.sha256.to_uppercase(), "size": p1.data.len() }).to_string())),
        ("wrong size", Some(json!({ "sha256": p1.sha256, "size": 5 }).to_string())),
        ("wrong hash", Some(json!({ "sha256": p2.sha256 }).to_string())),
        ("hash not text", Some(json!({ "sha256": 5 }).to_string())),
        ("not json", Some("{".into())),
    ];
    let loaded = |r: InstallResult<PluginBinary>| r.map(|r| json!({ "sha256": r.sha256, "size": r.data.len(), "source": r.source }));
    for (what, text) in manifests {
        let m = join(&[&loc, &format!("{what}.json")]);
        if let Some(text) = &text {
            std::fs::write(&m, text).unwrap();
        }
        let r = load_plugin(&PluginLocation { binary: binary.clone(), manifest: text.map(|_| m) }).await;
        plain_step(&mut c, &format!("loadPlugin: {what}"), loaded(r), &Log::default());
    }
    let r = load_plugin(&PluginLocation { binary: join(&[&loc, "none.rel"]), manifest: Some(join(&[&loc, "good.json"])) }).await;
    plain_step(&mut c, "loadPlugin: no binary, packaged", loaded(r), &Log::default());
    let r = load_plugin(&PluginLocation { binary: join(&[&loc, "none.rel"]), manifest: None }).await;
    plain_step(&mut c, "loadPlugin: no binary, development", loaded(r), &Log::default());
    let r = load_plugin(&PluginLocation { binary: binary.clone(), manifest: Some(join(&[&loc, "none.json"])) }).await;
    plain_step(&mut c, "loadPlugin: manifest missing", loaded(r), &Log::default());

    // The smaller functions.
    let lone = c.at("lone");
    let prune_card = join(&[&lone, "prune", "sd.raw"]);
    std::fs::create_dir_all(join(&[&lone, "prune"])).unwrap();
    std::fs::copy(&cards.full, &prune_card).unwrap();
    let pruned = |r: InstallResult<PruneResult>| r.map(|r| json!({ "deleted": r.deleted, "freeBytes": r.free_bytes }));
    let prune_step = |c: &mut Ctx, name: &str, r: InstallResult<PruneResult>, logs: &Log, look: bool| {
        let (_, progress) = self::logs();
        let look = if look { card_tree(c, &prune_card) } else { Map::new() };
        c.push(name, pruned(r), logs, &progress, look);
    };
    let l = Log::default();
    let r = prune_game_replays(&prune_card, PruneOptions { low_free_bytes: Some(1000.0), ..PruneOptions::default() }).await;
    prune_step(&mut c, "pruneGameReplays: enough room", r, &l, true);
    let l = Log::default();
    let s = sink(&l);
    let r = prune_game_replays(&prune_card, PruneOptions { low_free_bytes: Some(2_000_000.0), target_free_bytes: Some(1_500_000.0), log: Some(&s), ..PruneOptions::default() }).await;
    prune_step(&mut c, "pruneGameReplays: two go", r, &l, true);
    let l = Log::default();
    let s = sink(&l);
    let protected = vec![join(&[&lone, "prune"])];
    let r = prune_game_replays(&prune_card, PruneOptions { low_free_bytes: Some(9_000_000.0), protected_paths: &protected, log: Some(&s), ..PruneOptions::default() }).await;
    prune_step(&mut c, "pruneGameReplays: protected", r, &l, true);
    let l = Log::default();
    let s = sink(&l);
    let r = prune_game_replays(&prune_card, PruneOptions { low_free_bytes: Some(9_000_000.0), target_free_bytes: Some(9_000_000.0), log: Some(&s), ..PruneOptions::default() }).await;
    prune_step(&mut c, "pruneGameReplays: all go", r, &l, true);
    let l = Log::default();
    let s = sink(&l);
    let r = prune_game_replays(&cards.fat16, PruneOptions { log: Some(&s), ..PruneOptions::default() }).await;
    prune_step(&mut c, "pruneGameReplays: FAT16", r, &l, false);

    let patch_card = join(&[&lone, "patch", "sd.raw"]);
    std::fs::create_dir_all(join(&[&lone, "patch"])).unwrap();
    std::fs::copy(&cards.names, &patch_card).unwrap();
    let patch_step = |c: &mut Ctx, name: &str, r: InstallResult<()>, logs: &Log, look: bool| {
        let (_, progress) = self::logs();
        let look = if look { card_tree(c, &patch_card) } else { Map::new() };
        c.push(name, r.map(|_| Value::Null), logs, &progress, look);
    };
    let l = Log::default();
    let s = sink(&l);
    let r = patch_image(&patch_card, &pattern(5000, 60), "/Project+/pf/plugins/New Plugin.rel", PatchImageOptions { log: Some(&s), ..PatchImageOptions::default() }).await;
    patch_step(&mut c, "patchImage: a new file", r, &l, true);
    let l = Log::default();
    let s = sink(&l);
    let remove = vec!["/Project+/pf/plugins/Pokémon Trainer.rel".to_owned(), "/none.bin".to_owned()];
    let r = patch_image(&patch_card, &pattern(6000, 61), "/a file with a rather long name.bin", PatchImageOptions { remove_paths: &remove, log: Some(&s), ..PatchImageOptions::default() }).await;
    patch_step(&mut c, "patchImage: removing and replacing", r, &l, true);
    let upper = vec![patch_card.to_uppercase()];
    let r = patch_image(&patch_card, &pattern(10, 62), "/x.bin", PatchImageOptions { protected_paths: &upper, ..PatchImageOptions::default() }).await;
    patch_step(&mut c, "patchImage: protected", r, &Log::default(), false);
    let r = patch_image(&patch_card, &pattern(10, 63), "/bad*name.bin", PatchImageOptions::default()).await;
    patch_step(&mut c, "patchImage: a bad name", r, &Log::default(), true);
    let r = patch_image(&patch_card, &pattern(40_000_000, 64), "/huge.bin", PatchImageOptions::default()).await;
    patch_step(&mut c, "patchImage: too large", r, &Log::default(), true);
    let none = c.at("none.raw");
    for (card, sd_path) in [
        (&patch_card, "/Project+/pf/plugins/New Plugin.rel"),
        (&patch_card, "/project+/PF/plugins/new plugin.REL"),
        (&patch_card, "/Project+/pf"),
        (&patch_card, "/none"),
        (&cards.names, "/Project+/pf/fighter/日本語/ファイル.txt"),
        (&cards.fat16, "/Project+"),
        (&cards.garbage, "/x"),
        (&none, "/x"),
    ] {
        let r = read_file_hash_from_image(card, sd_path).await;
        let name = format!("readFileHashFromImage: {} {sd_path}", ppo_dolphin_base::node_path::basename(card));
        plain_step(&mut c, &name, Ok(json!(r)), &Log::default());
    }
    for card in [&cards.plain, &cards.names, &cards.full, &cards.fat16, &cards.garbage, &none] {
        let r = describe_sd_card(card).await;
        plain_step(&mut c, &format!("describeSdCard: {}", ppo_dolphin_base::node_path::basename(card)), Ok(json!(r)), &Log::default());
    }
    let r = stat_sd_source(&cards.plain).await.map(|s| s.to_json()).unwrap_or(Value::Null);
    plain_step(&mut c, "statSdSource", Ok(r), &Log::default());
    let r = stat_sd_source(&none).await.map(|s| s.to_json()).unwrap_or(Value::Null);
    plain_step(&mut c, "statSdSource: none", Ok(r), &Log::default());
    let r = assert_not_protected(&join(&[&lone, "x", "y"]), &[join(&[&lone, "X"])]).await;
    plain_step(&mut c, "assertNotProtected: inside", r.map(|_| Value::Null), &Log::default());
    let r = assert_not_protected(&patch_card, std::slice::from_ref(&patch_card)).await;
    plain_step(&mut c, "assertNotProtected: same file", r.map(|_| Value::Null), &Log::default());
    let r = assert_not_protected(&join(&[&lone, "xy"]), &[join(&[&lone, "x"])]).await;
    plain_step(&mut c, "assertNotProtected: beside", r.map(|_| Value::Null), &Log::default());

    let before = stat_sd_source(&w.source).await.unwrap();
    let moved = join(&[&w.dir, "Moved", "sd.raw"]);
    std::fs::create_dir_all(join(&[&w.dir, "Moved"])).unwrap();
    std::fs::copy(&w.source, &moved).unwrap();
    set_mtime(&moved, SOURCE_TIME + 5);
    let r = relocate_patched_sd_source(&w.out, &SdSource { mtime_ms: 1.0, ..before.clone() }, &moved).await;
    plain_step(&mut c, "relocatePatchedSdSource: not from it", r.map(|b| json!(b)), &Log::default());
    let r = relocate_patched_sd_source(&w.out, &before, &moved).await;
    let (l, progress) = logs();
    let look = case_look(&c, &w.out);
    c.push("relocatePatchedSdSource: moved", r.map(|b| json!(b)), &l, &progress, look);
    let r = relocate_patched_sd_source(&c.at("nowhere"), &before, &moved).await;
    plain_step(&mut c, "relocatePatchedSdSource: no manifest", r.map(|b| json!(b)), &Log::default());

    // ------------------------------------------------------------ sd_card_in_place
    let ours = file("/Project+/pf/plugins/PPOnline.rel", p1.data.clone());
    let own = file("/Project+/codes/netplay.gct", pattern(1700, 70));
    let fresh = file("/Project+/Nouveau dossier/données.bin", pattern(900, 71));
    let d = InPlacePrune::Default;
    let i = place(&c, "i", &cards.plain);
    let three = [ours.clone(), own.clone(), fresh.clone()];
    prepare(&mut c, &i, "in place: written", &three, false, d).await;
    prepare(&mut c, &i, "in place: unchanged", &three, false, d).await;
    prepare(&mut c, &i, "in place: in use, unchanged", &three, true, d).await;
    prepare(&mut c, &i, "in place: in use, a change", std::slice::from_ref(&ours), true, d).await;
    let renamed = file("/PROJECT+/nouveau dossier/DONNÉES.BIN", fresh.data.clone());
    prepare(&mut c, &i, "in place: one dropped", &[ours.clone(), renamed], false, d).await;
    write_on_card(&i.image, &ours.sd_path, &pattern(50, 72));
    prepare(&mut c, &i, "in place: the card changed under us", std::slice::from_ref(&own), false, d).await;
    prepare(&mut c, &i, "in place: restored", &[], false, d).await;
    prepare(&mut c, &i, "in place: restored again", &[], false, d).await;
    let r = forget_card_in_place(&i.image).await;
    let (l, progress) = logs();
    let look = place_look(&c, &i);
    c.push("in place: forget", r.map(|_| Value::Null), &l, &progress, look);
    let r = read_in_place_state(&i.image).await;
    plain_step(&mut c, "readInPlaceState: none", Ok(state_json(r)), &Log::default());
    std::fs::create_dir_all(in_place_state_dir(&i.image)).unwrap();
    std::fs::write(join(&[&in_place_state_dir(&i.image), "state.json"]), r#"{"version":2,"written":[],"originals":[]}"#).unwrap();
    prepare(&mut c, &i, "in place: a state of another version", std::slice::from_ref(&ours), false, d).await;

    let n = place(&c, "n", &cards.names);
    let named = [file("/Project+/pf/fighter/日本語/ファイル.txt", pattern(2500, 73)), file("/a file with a rather long name.bin", pattern(10, 74))];
    prepare(&mut c, &n, "in place, names: written", &named, false, d).await;
    let r = read_in_place_state(&n.image).await;
    plain_step(&mut c, "readInPlaceState: names", Ok(state_json(r)), &Log::default());
    prepare(&mut c, &n, "in place, names: restored", &[], false, d).await;

    let fl = place(&c, "full", &cards.full);
    let sizes2 = InPlacePrune::Sizes(PruneSizes { low_free_bytes: 2_000_000.0, target_free_bytes: 1_100_000.0 });
    prepare(&mut c, &fl, "in place, full: replays pruned", std::slice::from_ref(&ours), false, sizes2).await;
    let huge = [ours.clone(), file("/huge.bin", pattern(3_000_000, 75))];
    prepare(&mut c, &fl, "in place, full: too large", &huge, false, InPlacePrune::Off).await;

    let x = place(&c, "fat16", &cards.fat16);
    prepare(&mut c, &x, "in place: FAT16", std::slice::from_ref(&ours), false, d).await;
    for (name, image) in [("in place: no card", c.at("inplace/none.raw")), ("in place: a folder", c.at("inplace"))] {
        let l = Log::default();
        let s = sink(&l);
        let r = prepare_card_in_place(InPlaceOptions { log: Some(&s), ..InPlaceOptions::new(&image, &[]) }).await;
        plain_step(&mut c, name, r.map(|r| json!({ "image": r.image, "action": r.action.as_str() })), &l);
    }
    let l = Log::default();
    let s = sink(&l);
    let r = wait_for_card(&c.at("inplace/none.raw"), WaitForCard { log: Some(&s), ..WaitForCard::default() }).await;
    plain_step(&mut c, "waitForCard: no card", r.map(|_| Value::Null), &l);

    let rc = place(&c, "record", &cards.plain);
    write_on_card(&rc.image, &ours.sd_path, &ours.data);
    write_on_card(&rc.image, &own.sd_path, &own.data);
    let written = [
        SdFileHash { sd_path: ours.sd_path.clone(), sha256: sha256(&ours.data) },
        SdFileHash { sd_path: own.sd_path.clone(), sha256: sha256(&own.data) },
    ];
    let r = record_card_in_place(&rc.image, &cards.plain, &written).await;
    let (l, progress) = logs();
    let look = place_look(&c, &rc);
    c.push("recordCardInPlace", r.map(|_| Value::Null), &l, &progress, look);
    prepare(&mut c, &rc, "recordCardInPlace, then restored", &[], false, d).await;

    let o = place(&c, "online", &cards.plain);
    let made = Arc::new(Mutex::new(0u32));
    let own_path = own.sd_path.clone();
    let online = |name: &str, key: &str, in_use: bool| {
        let made = made.clone();
        let own_path = own_path.clone();
        let image = o.image.clone();
        let key = key.to_owned();
        let name = name.to_owned();
        async move {
            let (logs, progress) = logs();
            let log = sink(&logs);
            let m = made.clone();
            let make = move || async move {
                let n = {
                    let mut n = m.lock().unwrap();
                    *n += 1;
                    *n
                };
                Ok(vec![file(&own_path, pattern(1000, 80 + n)), file("/Project+/extra.bin", pattern(10, 90 + n))])
            };
            let r = card_online_files(&image, &key, make, CardOnlineFiles { in_use, log: Some(&log) })
                .await
                .map(|files| json!(files.iter().map(|f| json!({ "sdPath": f.sd_path, "sha256": sha256(&f.data) })).collect::<Vec<_>>()));
            (name, r, logs, progress, *made.lock().unwrap())
        }
    };
    for (name, key, in_use) in [("cardOnlineFiles: made", "k1", false), ("cardOnlineFiles: kept", "k1", false)] {
        let (name, r, l, p, m) = online(name, key, in_use).await;
        let mut look = place_look(&c, &o);
        look.insert("made".into(), json!(m));
        look.insert("recordText".into(), c.text_of(&join(&[&o.dir, "sd.raw.online", "files.json"])));
        c.push(&name, r, &l, &p, look);
    }
    prepare(&mut c, &o, "cardOnlineFiles: written", &[ours.clone(), own.clone()], false, d).await;
    for (name, key, in_use) in [("cardOnlineFiles: another key, in use", "k2", true), ("cardOnlineFiles: another key", "k2", false), ("cardOnlineFiles: a kept file changed", "k2", false)] {
        if name == "cardOnlineFiles: a kept file changed" {
            std::fs::write(join(&[&o.dir, "sd.raw.online", "files", "1.bin"]), "changed").unwrap();
        }
        let (name, r, l, p, m) = online(name, key, in_use).await;
        let mut look = place_look(&c, &o);
        look.insert("made".into(), json!(m));
        look.insert("recordText".into(), c.text_of(&join(&[&o.dir, "sd.raw.online", "files.json"])));
        c.push(&name, r, &l, &p, look);
    }

    clock::fix_for_tests(None);
    c.compare();
}
