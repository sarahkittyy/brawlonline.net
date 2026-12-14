//! The snapshot maker's NAND copy against Node's `fs.promises.cp` with the manager's filter:
//! tests/golden/nand_copy.json (nand_copy.golden.js, run with the launcher's Electron as Node) on a
//! made-up NAND with links in it (to a file in it by an absolute and a relative target, to a folder
//! outside it, a junction, a link whose target is gone, a link to a file of 64 MiB), a file of
//! 64 MiB, a read-only file and a read-only folder. Making the links needs Windows' symbolic-link
//! right (Developer Mode or an administrator), as the script does.

#![cfg(windows)]

use ppo_common::testing::assert_same_json;
use ppo_dolphin::nand_copy::copy_nand;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/nand_copy.json")).unwrap()
}

fn set_readonly(p: &Path, readonly: bool) {
    let mut permissions = fs::metadata(p).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(readonly);
    fs::set_permissions(p, permissions).unwrap();
}

/// The script's NAND, made the same way (a junction with `mklink /J`, as Node's "junction" makes one).
fn make_nand(root: &Path) -> std::path::PathBuf {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let nand = root.join("Wii");
    let outside = root.join("outside");
    let data = nand.join("title").join("00010000").join("52534245").join("data");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("rsbe.dat"), "save").unwrap();
    fs::create_dir_all(nand.join("shared2").join("sys")).unwrap();
    fs::write(nand.join("shared2").join("sys").join("SYSCONF"), "conf").unwrap();
    fs::File::create(nand.join("big.img")).unwrap().set_len(64 * 1024 * 1024).unwrap();
    fs::write(nand.join("readonly.bin"), "ro").unwrap();
    set_readonly(&nand.join("readonly.bin"), true);
    fs::create_dir(nand.join("rofolder")).unwrap();
    fs::write(nand.join("rofolder").join("in.txt"), "in").unwrap();
    set_readonly(&nand.join("rofolder"), true);
    fs::create_dir_all(outside.join("sd")).unwrap();
    fs::write(outside.join("sd").join("card.txt"), "card").unwrap();
    symlink_file(nand.join("shared2").join("sys").join("SYSCONF"), nand.join("conf-absolute")).unwrap();
    symlink_file(Path::new("shared2").join("sys").join("SYSCONF"), nand.join("conf-relative")).unwrap();
    symlink_dir(Path::new("..").join("shared2"), nand.join("title").join("shared-relative")).unwrap();
    symlink_dir(outside.join("sd"), nand.join("sd-link")).unwrap();
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(nand.join("sd-junction"))
        .arg(outside.join("sd"))
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    symlink_file(outside.join("gone.txt"), nand.join("dangling")).unwrap();
    symlink_file(nand.join("big.img"), nand.join("big-link")).unwrap();
    nand
}

/// `fs.readlinkSync` as libuv answers it: without the `\\?\` of an absolute target.
fn readlink(p: &Path) -> String {
    let text = fs::read_link(p).unwrap().to_string_lossy().into_owned();
    text.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(text)
}

fn listing(dir: &Path, prefix: &str, root: &str) -> Vec<Value> {
    let mut names: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let p = dir.join(&name);
        let st = fs::symlink_metadata(&p).unwrap();
        let read_only = st.permissions().readonly();
        if st.file_type().is_symlink() {
            let reaches = match fs::metadata(&p) {
                Ok(m) if m.is_dir() => "folder",
                Ok(_) => "file",
                Err(_) => "nothing",
            };
            out.push(json!({ "name": format!("{prefix}{name}"), "link": readlink(&p).replace(root, "<tmp>"), "reaches": reaches, "readOnly": read_only }));
        } else if st.is_dir() {
            out.push(json!({ "name": format!("{prefix}{name}"), "folder": true, "readOnly": read_only }));
            out.extend(listing(&p, &format!("{prefix}{name}/"), root));
        } else {
            let text = (st.len() < 100).then(|| fs::read(&p).unwrap().iter().map(|&b| char::from(b)).collect::<String>());
            out.push(json!({ "name": format!("{prefix}{name}"), "size": st.len(), "text": text, "readOnly": read_only }));
        }
    }
    out
}

#[tokio::test]
async fn golden_the_nand_copy_makes_links_again_as_nodes_cp() {
    let g = golden();
    let tmp = tempfile::Builder::new().prefix("ppo-nand-copy-").tempdir().unwrap();
    let root = tmp.path().to_string_lossy().into_owned();
    let nand = make_nand(tmp.path());
    let mut cases = Vec::new();
    for name in ["User", "User again", "User missing"] {
        let user = tmp.path().join(name);
        fs::create_dir_all(user.join(if name == "User missing" { "" } else { "Config" })).unwrap();
        if name == "User missing" {
            fs::rename(&nand, tmp.path().join("Wii moved")).unwrap();
        }
        let dest = user.join("Wii");
        let error = match copy_nand(&nand.to_string_lossy(), &dest.to_string_lossy()).await {
            Ok(()) => Value::Null,
            Err(err) => json!({ "text": format!("Error: {}", err.message).replace(&root, "<tmp>"), "code": err.code }),
        };
        let files = if dest.exists() { json!(listing(&dest, "", &root)) } else { Value::Null };
        cases.push(json!({ "dest": dest.to_string_lossy().replace(&root, "<tmp>"), "error": error, "files": files }));
    }
    assert_same_json(&json!(cases), &g["cases"], "the copies");
    for p in [tmp.path().join("Wii moved"), tmp.path().join("User").join("Wii"), tmp.path().join("User again").join("Wii")] {
        for name in ["rofolder", "readonly.bin"] {
            if p.join(name).exists() {
                set_readonly(&p.join(name), false);
            }
        }
    }
}
