//! fat32, fat32_writer and testing/fat_image against tests/golden/fat.json.

use std::collections::{HashSet, VecDeque};
use std::path::Path;

use ppo_brawl_assets::fat32::{write_at, BufferReader, FatDirEntry, FatImage};
use ppo_brawl_assets::fat32_writer::{Fat32Volume, FatDateTime, FatWriterEntry};
use ppo_brawl_assets::testing::fat_image::{build_fat, make_empty_fat32_image, pattern, BuildFat, EmptyFat32, Node};
use ppo_brawl_assets::{Error, Result};
use serde_json::{json, Value};

use crate::common::{self, differs, digest, gen, sha256, TempDir};

/// The script's `tried`: `{ ok }`, or `{ error, fat }` for what was thrown.
fn tried<T>(r: Result<T>, ok: impl FnOnce(T) -> Value) -> Value {
    match r {
        Ok(v) => json!({ "ok": ok(v) }),
        Err(e) => thrown(&e),
    }
}

fn thrown(e: &Error) -> Value {
    json!({ "error": e.message, "fat": e.is_fat() })
}

fn image_digest(b: &[u8]) -> Value {
    // Whole pages of zeros first: this is not built with optimisations.
    const PAGE: usize = 4096;
    let zeros = [0u8; PAGE];
    let mut used = b.len();
    while used >= PAGE && b[used - PAGE..used] == zeros {
        used -= PAGE;
    }
    while used > 0 && b[used - 1] == 0 {
        used -= 1;
    }
    json!({ "sha256": sha256(&b[..used]), "size": b.len(), "used": used })
}

fn dir_entry(e: &FatDirEntry) -> Value {
    json!({
        "firstCluster": e.first_cluster,
        "isDirectory": e.is_directory,
        "name": e.name,
        "shortName": e.short_name,
        "size": e.size,
    })
}

fn writer_entry(e: &FatWriterEntry) -> Value {
    json!({
        "attr": e.attr,
        "firstCluster": e.first_cluster,
        "isDirectory": e.is_directory,
        "name": e.name,
        "shortName": e.short_name,
        "size": e.size,
        "slotOffsets": e.slot_offsets,
    })
}

fn depth(p: &str) -> usize {
    p.matches('/').count()
}

/// The script's `readerView`.
fn reader_view(open: Result<FatImage>) -> Value {
    let mut image = match open {
        Ok(image) => image,
        Err(e) => return thrown(&e),
    };
    let mut dirs: Vec<Value> = Vec::new();
    let mut files: Vec<Value> = Vec::new();
    let mut queue: VecDeque<String> = VecDeque::from([String::new()]);
    let mut file_count = 0;
    while dirs.len() < 60 {
        let Some(p) = queue.pop_front() else { break };
        let listing = image.readdir(&p);
        dirs.push(json!([p, tried(listing.clone(), |l| l.iter().map(dir_entry).collect())]));
        if let Ok(entries) = listing {
            for e in entries {
                let child = format!("{p}/{}", e.name);
                if e.is_directory {
                    if depth(&child) <= 5 {
                        queue.push_back(child);
                    }
                } else if file_count < 80 {
                    file_count += 1;
                    let mut row = vec![json!(child), tried(image.read_file(&child), |b| digest(&b))];
                    if file_count <= 6 {
                        let short = format!("{p}/{}", e.short_name);
                        row.push(tried(image.read_file(&short.to_lowercase().replace('/', "\\")), |b| digest(&b)));
                        row.push(tried(image.stat(&child.to_uppercase()), |e| e.as_ref().map_or(Value::Null, dir_entry)));
                        row.push(tried(image.exists(&format!("{child}/x")), Value::Bool));
                    }
                    files.push(Value::Array(row));
                }
            }
        }
    }
    let runs = tried(image.files(), |list| {
        list.iter().map(|f| json!({ "runs": f.runs.iter().map(|r| json!([r.0, r.1])).collect::<Vec<_>>(), "size": f.size })).collect()
    });
    let missing = json!([
        tried(image.read_file("/no such file.bin"), |b| digest(&b)),
        tried(image.readdir("/no/such/folder"), |l| l.iter().map(dir_entry).collect()),
        tried(image.stat(""), |e| e.as_ref().map_or(Value::Null, dir_entry)),
        tried(image.exists("\\"), Value::Bool),
    ]);
    let view = json!({
        "fatType": image.fat_type,
        "partStart": image.part_start,
        "clusterSize": image.cluster_size(),
        "dirs": dirs,
        "files": files,
        "runs": runs,
        "missing": missing,
    });
    image.close().unwrap();
    view
}

/// The script's `volumeView`.
fn volume_view(vol: &Fat32Volume) -> Value {
    let mut dirs: Vec<Value> = Vec::new();
    let mut files: Vec<Value> = Vec::new();
    let mut queue: VecDeque<(String, u32)> = VecDeque::from([(String::new(), vol.root_cluster)]);
    let mut visited: HashSet<u32> = HashSet::from([vol.root_cluster]);
    let mut file_count = 0;
    while dirs.len() < 60 {
        let Some((p, cluster)) = queue.pop_front() else { break };
        let listing = vol.list_dir(cluster);
        dirs.push(json!([p, cluster, tried(listing.clone(), |l| l.iter().map(writer_entry).collect())]));
        if let Ok(entries) = listing {
            for e in entries {
                let child = format!("{p}/{}", e.name);
                let chain = tried(vol.chain(e.first_cluster), |c| json!(c.len()));
                if e.is_directory {
                    if depth(&child) <= 5 && !visited.contains(&e.first_cluster) {
                        visited.insert(e.first_cluster);
                        queue.push_back((child.clone(), e.first_cluster));
                    }
                    files.push(json!([child, chain]));
                } else if file_count < 80 {
                    file_count += 1;
                    files.push(json!([child, chain, tried(vol.read_file(&child), |b| digest(&b))]));
                }
            }
        }
    }
    let entry = |e: Option<FatWriterEntry>| e.as_ref().map_or(Value::Null, writer_entry);
    json!({
        "writable": vol.writable,
        "base": vol.base,
        "bytesPerSector": vol.bytes_per_sector,
        "sectorsPerCluster": vol.sectors_per_cluster,
        "rootCluster": vol.root_cluster,
        "clusterCount": vol.cluster_count,
        "clusterSize": vol.cluster_size(),
        "free": vol.free_clusters(),
        "check": { "ok": vol.check() },
        "dirs": dirs,
        "files": files,
        "lookups": [
            tried(vol.lookup("/"), entry),
            tried(vol.lookup(""), entry),
            tried(vol.lookup("/no such/thing"), entry),
            tried(vol.read_file("/"), |b| digest(&b)),
        ],
    })
}

fn gen_of(spec: &Value) -> Vec<u8> {
    gen(spec[0].as_u64().unwrap() as u32, spec[1].as_u64().unwrap() as usize, spec[2].as_u64().unwrap() as u32)
}

fn to_node(t: &Value) -> Node {
    Node {
        name: t["name"].as_str().unwrap().to_string(),
        children: t.get("children").map(|c| c.as_array().unwrap().iter().map(to_node).collect()),
        data: t.get("data").map(gen_of),
        fragment: t.get("fragment").and_then(Value::as_bool).unwrap_or(false),
        lower_case: t.get("lowerCase").and_then(Value::as_bool).unwrap_or(false),
        deleted: t.get("deleted").and_then(Value::as_bool).unwrap_or(false),
    }
}

fn build_of(case: &Value) -> Vec<u8> {
    build_fat(&BuildFat {
        fat: case["fat"].as_u64().unwrap() as u8,
        partitioned: case["partitioned"].as_bool().unwrap(),
        tree: case["tree"].as_array().unwrap().iter().map(to_node).collect(),
    })
}

fn muts_of(v: &Value) -> Vec<(usize, u8)> {
    v.as_array().unwrap().iter().map(|m| (m[0].as_u64().unwrap() as usize, m[1].as_u64().unwrap() as u8)).collect()
}

fn mutate(b: &mut [u8], muts: &[(usize, u8)]) {
    for &(pos, value) in muts {
        if pos < b.len() {
            b[pos] = value;
        }
    }
}

fn patch(file: &Path, muts: &[(usize, u8)]) {
    let fh = std::fs::OpenOptions::new().read(true).write(true).open(file).unwrap();
    let size = fh.metadata().unwrap().len() as usize;
    for &(pos, value) in muts {
        if pos < size {
            write_at(&fh, &[value], pos as u64).unwrap();
        }
    }
}

fn empty_of(opts: &Value) -> EmptyFat32 {
    let default = EmptyFat32::default();
    EmptyFat32 {
        partitioned: opts.get("partitioned").and_then(Value::as_bool).unwrap_or(false),
        clusters: opts.get("clusters").and_then(Value::as_u64).map_or(default.clusters, |c| c as u32),
        sectors_per_cluster: opts
            .get("sectorsPerCluster")
            .and_then(Value::as_u64)
            .map_or(default.sectors_per_cluster, |c| c as u8),
    }
}

fn now_of(v: &Value) -> FatDateTime {
    let n = |i: usize| v[i].as_i64().unwrap();
    FatDateTime {
        year: n(0) as i32,
        month: n(1) as u32,
        day: n(2) as u32,
        hours: n(3) as u32,
        minutes: n(4) as u32,
        seconds: n(5) as u32,
    }
}

/// The built images of the "buildFat" cases, by their number; the last one built is kept.
struct Builds {
    specs: Vec<Value>,
    last: Option<(usize, Vec<u8>)>,
    /// The image file on disk and which build it holds.
    on_disk: Option<usize>,
}

impl Builds {
    fn image(&mut self, of: usize) -> &Vec<u8> {
        if self.last.as_ref().map(|l| l.0) != Some(of) {
            self.last = Some((of, build_of(&self.specs[of])));
        }
        &self.last.as_ref().unwrap().1
    }
}

fn writes(case: &Value, builds: &mut Builds, tmp: &TempDir) -> Value {
    let file = tmp.join("write.raw");
    let start = &case["start"];
    if let Some(empty) = start.get("empty") {
        make_empty_fat32_image(&file, empty_of(empty)).unwrap();
    } else {
        let mut img = builds.image(start["of"].as_u64().unwrap() as usize).clone();
        mutate(&mut img, &muts_of(&start["muts"]));
        std::fs::write(&file, img).unwrap();
    }
    let writable = case["writable"].as_bool().unwrap();
    let now = now_of(&case["now"]);
    let open = || {
        Fat32Volume::open_with(&file, writable).map(|mut v| {
            v.set_now(Some(now));
            v
        })
    };
    let mut v = match open() {
        Ok(v) => v,
        Err(e) => return json!({ "opened": thrown(&e) }),
    };
    let null = |_| Value::Null;
    let mut results: Vec<Value> = Vec::new();
    for op in case["ops"].as_array().unwrap() {
        let what = op[0].as_str().unwrap();
        let p = op.get(1).and_then(Value::as_str).unwrap_or("");
        results.push(match what {
            "writeFile" => tried(v.write_file(p, &gen_of(&op[2])), null),
            "delete" => tried(v.delete(p), Value::Bool),
            "mkdir" => tried(v.mkdir(p), |c| json!(c)),
            "flush" => tried(v.flush(), null),
            "reopen" => {
                let closed = tried(v.close(), null);
                v = open().unwrap();
                closed
            }
            "readFile" => tried(v.read_file(p), |b| digest(&b)),
            "lookup" => tried(v.lookup(p), |e| e.as_ref().map_or(Value::Null, writer_entry)),
            _ => json!([{ "ok": v.check() }, v.free_clusters()]),
        });
    }
    let before = volume_view(&v);
    let closed = tried(v.close(), null);
    let image = image_digest(&std::fs::read(&file).unwrap());
    let after = tried(Fat32Volume::open(&file), |mut again| {
        let found = json!({ "check": again.check(), "free": again.free_clusters() });
        again.close().unwrap();
        found
    });
    let reader = reader_view(FatImage::open(&file));
    json!({ "results": results, "before": before, "closed": closed, "image": image, "after": after, "reader": reader })
}

fn opens<T>(r: Result<T>) -> Value {
    tried(r, |_| json!("opened"))
}

#[test]
fn fat_images_are_built_read_and_written_as_the_original_does() {
    let tmp = TempDir::new("fat-golden-");
    let image_file = tmp.join("image.raw");
    let mut builds = Builds { specs: Vec::new(), last: None, on_disk: None };
    common::run_cases("fat.json", |_, case| {
        let out = &case["out"];
        match case["fn"].as_str().unwrap() {
            "pattern" => {
                let b = pattern(case["n"].as_u64().unwrap() as usize, case["seed"].as_u64().unwrap() as u32);
                differs(out, Ok(digest(&b)))
            }
            "buildFat" => {
                builds.specs.push(case.clone());
                let of = builds.specs.len() - 1;
                let img = builds.image(of);
                let reader = reader_view(FatImage::from_reader(BufferReader::new(img.clone())));
                differs(out, Ok(json!({ "image": image_digest(img), "reader": reader })))
            }
            "reader" => {
                let mut copy = builds.image(case["of"].as_u64().unwrap() as usize).clone();
                mutate(&mut copy, &muts_of(&case["muts"]));
                differs(out, Ok(reader_view(FatImage::from_reader(BufferReader::new(copy)))))
            }
            "volume" => {
                let of = case["of"].as_u64().unwrap() as usize;
                let muts = muts_of(&case["muts"]);
                if builds.on_disk != Some(of) {
                    std::fs::write(&image_file, builds.image(of)).unwrap();
                    builds.on_disk = Some(of);
                }
                patch(&image_file, &muts);
                let view = match Fat32Volume::open(&image_file) {
                    Ok(mut vol) => {
                        let view = volume_view(&vol);
                        vol.close().unwrap();
                        view
                    }
                    Err(e) => thrown(&e),
                };
                let reader = if muts.is_empty() { reader_view(FatImage::open(&image_file)) } else { Value::Null };
                let img = builds.image(of);
                let back: Vec<(usize, u8)> = muts.iter().filter(|m| m.0 < img.len()).map(|m| (m.0, img[m.0])).collect();
                patch(&image_file, &back);
                differs(out, Ok(json!({ "view": view, "reader": reader })))
            }
            "empty" => {
                let file = tmp.join("empty.raw");
                make_empty_fat32_image(&file, empty_of(&case["opts"])).unwrap();
                let image = image_digest(&std::fs::read(&file).unwrap());
                let view = match Fat32Volume::open(&file) {
                    Ok(mut vol) => {
                        let view = volume_view(&vol);
                        vol.close().unwrap();
                        view
                    }
                    Err(e) => thrown(&e),
                };
                let reader = reader_view(FatImage::open(&file));
                differs(out, Ok(json!({ "image": image, "view": view, "reader": reader })))
            }
            "write" => differs(out, Ok(writes(case, &mut builds, &tmp))),
            "other" => {
                let name = case["name"].as_str().unwrap();
                let bytes: Option<Vec<u8>> = match name {
                    "zeros-4096" => Some(vec![0; 4096]),
                    "zeros-100" => Some(vec![0; 100]),
                    "empty" => Some(Vec::new()),
                    "noise" => Some(gen(3, 4096, 5)),
                    "signature" => {
                        let mut b = vec![0u8; 1024];
                        b[510] = 0x55;
                        b[511] = 0xaa;
                        Some(b)
                    }
                    _ => None,
                };
                let file = if name == "folder" { tmp.path().to_path_buf() } else { tmp.join(name) };
                if let Some(bytes) = &bytes {
                    std::fs::write(&file, bytes).unwrap();
                }
                let got = json!({
                    "reader": opens(FatImage::open(&file)),
                    "memory": bytes.map_or(Value::Null, |b| opens(FatImage::from_reader(BufferReader::new(b)))),
                    "volume": opens(Fat32Volume::open(&file)),
                    "writable": opens(Fat32Volume::open_with(&file, true)),
                });
                // The scratch folder's own path is "<tmp>" in the golden file, which was made on Windows.
                let tmp_text = tmp.path().to_string_lossy().into_owned();
                let got = common::canon(&got)
                    .replace(&serde_json::to_string(&tmp_text).unwrap().trim_matches('"').to_string(), "<tmp>")
                    .replace("<tmp>/", "<tmp>\\\\");
                let mut want = common::canon(out);
                let mut got = got;
                if cfg!(not(windows)) && name == "folder" {
                    // Windows' answer: libuv on Windows opens a folder for writing and fails at the read;
                    // on macOS and Linux the open fails (EISDIR, "open '<path>'"). Not compared there
                    // (UNIX_BUILD.md).
                    let drop_writable = |text: &str| {
                        let mut v: Value = serde_json::from_str(text).unwrap();
                        v.as_object_mut().unwrap().remove("writable");
                        common::canon(&v)
                    };
                    eprintln!("not compared on this system (Windows' answer): writable of a folder");
                    (got, want) = (drop_writable(&got), drop_writable(&want));
                }
                (got != want).then(|| format!("gave {got}, the original gave {want}"))
            }
            other => Some(format!("a case of no known kind: {other}")),
        }
    });
}

/// Where the port leaves the original (PORT_NOTES.md, "Looks wrong in the original"): a file written into a folder
/// whose entry names no cluster. The original then writes a sector of zeros over the first sector of the image;
/// everything else it does is done here too.
#[test]
fn a_folder_with_no_cluster_does_not_cost_the_card_its_first_sector() {
    let tmp = TempDir::new("fat-golden-");
    let file = tmp.join("image.raw");
    let tree = vec![Node::dir("D", Vec::new())];
    std::fs::write(&file, build_fat(&BuildFat { fat: 32, partitioned: false, tree })).unwrap();
    let mut vol = Fat32Volume::open_with(&file, true).unwrap();
    let d = vol.lookup("/D").unwrap().unwrap();
    vol.close().unwrap();
    let slot = *d.slot_offsets.last().unwrap();
    patch(&file, &[(slot as usize + 20, 0), (slot as usize + 21, 0), (slot as usize + 26, 0), (slot as usize + 27, 0)]);
    let before = std::fs::read(&file).unwrap()[..512].to_vec();

    let mut vol = Fat32Volume::open_with(&file, true).unwrap();
    vol.write_file("/D/x.txt", b"x").unwrap();
    vol.close().unwrap();

    assert_eq!(std::fs::read(&file).unwrap()[..512], before[..]);
    let mut vol = Fat32Volume::open(&file).unwrap();
    // The folder's old cluster, the file's, and the one the entry was written into: nothing names them.
    assert_eq!(vol.check(), ["3 allocated clusters are not reachable (lost chains)"]);
    assert_eq!(vol.lookup("/D/x.txt").unwrap(), None);
    vol.close().unwrap();
}
