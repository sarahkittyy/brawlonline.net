//! Puts GameBanana's mods through the launcher's own checks and writes the lists its pages read, one a
//! kind of mod (docs/design/skins-library.md §4.2). A daily task on the server (server/deploy/sarahvps2/
//! pp-check-mods.service), and by hand:
//!
//!     cargo run --release -p ppo-check-mods -- --lists ../../website/skins --card <Project+ card> --disc <extracted disc>
//!         --lists <dir>     the lists, brought up to date in place
//!         --state <dir>     what was checked, and with which checks (without it, all in the list with these);
//!                           a finished kind's list is copied to `ready/` in it, from where the server publishes it
//!         --game <dir>      instead of --card and --disc: `disc/` in it, and the card, fetched when it isn't there
//!         --seed <dir>      lists to start from where there is none under this build's rules
//!         --kind <name>     only this kind
//!         --ids 1,2         only these mods
//!         --downloads <n>   at once (default 4), --checks <n> (default 2)
//!
//! `--file <mod>` checks one skin mod on this machine instead, and prints one line of JSON, which `pp-admin mods --check`
//! takes (docs/design/own-mods.md section 4).
//!
//! Only mods that are new or changed since they were checked are downloaded, unless the checks are other
//! ones ([`Kind::basis`]). A download stays in memory, and what a check unpacks is deleted after it. Each
//! mod is checked in a process of its own: one that hangs or crashes there costs only itself.

mod game;
mod skins;
mod stages;

use futures::future::BoxFuture;
use futures::StreamExt;
use ppo_skins::checked::{CheckedMod, CheckedMods, Standing, VERSION};
use ppo_skins::library_setup::best_file;
use ppo_skins::listing::{Gamebanana, ListingItem, SkinListing};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::sync::Semaphore;

/// A kind of mod with a list of its own.
pub struct Kind {
    pub name: &'static str,
    /// Its list's file name.
    pub list: &'static str,
    /// The rules the list says it was made under: a launcher reads only a list of its own rules.
    pub rules: u32,
    /// The checks' source (build.rs): with another one every mod is checked again.
    pub basis: &'static str,
    /// The largest file the launcher installs.
    pub largest: u64,
    /// Mods (GameBanana's ids) we keep off the launcher's page: not checked, and hidden in the list.
    pub hidden: &'static [u64],
    /// Every mod of the kind there is.
    pub all: fn() -> BoxFuture<'static, Result<Vec<ListingItem>, String>>,
    /// What is in a mod's file (its name on GameBanana, its bytes). Run in the mod's own process. An error
    /// is one of ours, not the mod's: it gets no entry.
    pub check: fn(&Bench, &str, Vec<u8>) -> Result<Counts, String>,
}

const KINDS: [&Kind; 2] = [&skins::KIND, &stages::KIND];

/// What a check works with.
pub struct Bench {
    pub card: PathBuf,
    /// The extracted disc (it has `files/`).
    pub disc: PathBuf,
    /// An own folder, empty, deleted after the check.
    pub scratch: PathBuf,
}

/// What a check found.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Counts {
    pub costumes: u32,
    pub online: u32,
    pub offline: u32,
    /// For the log.
    pub notes: Vec<String>,
}

const CHECK_TIME: Duration = Duration::from_secs(240);
const TOO_LARGE: &str = "The file is too large.";
const GONE: &str = "The file is gone from its host.";
/// Runs that try a mod whose check fails, until the mod changes.
const TRIES: u32 = 3;

/// `run`, again after a while when it fails.
pub async fn tried<T, F: std::future::Future<Output = Result<T, String>>>(mut run: impl FnMut() -> F) -> Result<T, String> {
    let mut last = String::new();
    for wait in [0, 5, 20, 60] {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        match run().await {
            Err(e) if e != TOO_LARGE && e != GONE => last = e,
            done => return done,
        }
    }
    Err(last)
}

/// What is known of a kind's list beside what the launchers read.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct State {
    mods: BTreeMap<u64, Seen>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Seen {
    /// What it was checked with (the kind's basis and the Project+ release).
    basis: String,
    /// The mod's date then.
    updated: u64,
    /// Checks that failed on it (then it has no entry).
    #[serde(default)]
    failed: u32,
}

impl State {
    /// `i` has to be looked at.
    fn wants(&self, i: &ListingItem, id: u64, basis: &str) -> bool {
        self.mods.get(&id).is_none_or(|s| s.basis != basis || s.updated != i.updated || (1..TRIES).contains(&s.failed))
    }
}

fn read_list(path: &Path, rules: u32) -> Option<CheckedMods> {
    let list: CheckedMods = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (list.v == VERSION && list.rules == rules).then_some(list)
}

/// Takes the `hidden` mods out of what is to be looked at and hides them in the list; one that no longer is hidden is
/// looked at again.
fn hide(hidden: &[u64], mods: &mut BTreeMap<u64, ListingItem>, list: &mut CheckedMods, state: &mut State) {
    list.mods.retain(|id, m| {
        let shown_again = m.is_hidden() && !hidden.contains(id);
        if shown_again {
            state.mods.remove(id);
        }
        !shown_again
    });
    for id in hidden {
        state.mods.remove(id);
        if mods.remove(id).is_some() {
            list.mods.insert(*id, CheckedMod::hidden());
        }
    }
}

/// The list to go on from and its state: the one there, else `seed`'s, else an empty one.
fn start(path: &Path, state: Option<&Path>, seed: Option<&Path>, rules: u32, basis: &str) -> (CheckedMods, State) {
    // One without a state (the seed, one from git) was made with the checks it came with.
    let checked_now = |list: &CheckedMods| State {
        mods: list.mods.iter().map(|(id, m)| (*id, Seen { basis: basis.into(), updated: m.updated, failed: 0 })).collect(),
    };
    if let Some(list) = read_list(path, rules) {
        let state = state.and_then(|s| std::fs::read(s).ok()).and_then(|j| serde_json::from_slice(&j).ok()).unwrap_or_else(|| checked_now(&list));
        return (list, state);
    }
    match seed.and_then(|s| read_list(s, rules)) {
        Some(list) => {
            let state = checked_now(&list);
            (list, state)
        }
        None => (CheckedMods { v: VERSION, rules, mods: BTreeMap::new() }, State::default()),
    }
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| format!("{}: {e}", path.display()))
}

fn md5_of(bytes: &[u8]) -> String {
    use md5::Digest;
    md5::Md5::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

enum Outcome {
    Entry(CheckedMod, Vec<String>),
    /// Its check crashed, hung, or could not be made.
    Failed(String),
}

struct Run {
    kind: &'static Kind,
    card: PathBuf,
    disc: PathBuf,
    checks: Semaphore,
}

impl Run {
    /// `item`'s entry and how many bytes it took. An error: not looked at, the next run tries again.
    async fn look(&self, item: &ListingItem, same: Option<CheckedMod>) -> Result<(Outcome, usize), String> {
        let files = tried(|| Gamebanana.files(&item.id)).await?;
        if let Some(same) = same.filter(|b| b.is_of(&files)) {
            return Ok((Outcome::Entry(CheckedMod { updated: item.updated, ..same }, Vec::new()), 0));
        }
        let mut entry = CheckedMod { updated: item.updated, ..Default::default() };
        let Some(file) = best_file(&files).cloned() else { return Ok((Outcome::Entry(entry, Vec::new()), 0)) };
        (entry.file, entry.md5) = (file.id, file.md5.clone());
        let bytes = match tried(|| Gamebanana.download(&file, self.kind.largest, None)).await {
            Ok(got) => got.bytes,
            Err(e) if e == TOO_LARGE => return Ok((Outcome::Entry(entry, vec![e]), 0)),
            Err(e) => return Err(e),
        };
        if md5_of(&bytes) != file.md5 {
            return Err(format!("file {} has another MD5 than GameBanana says", file.id));
        }
        let size = bytes.len();
        let _turn = self.checks.acquire().await.map_err(|e| e.to_string())?;
        Ok(match self.check(&item.id, &file.name, &bytes).await {
            Ok(c) => {
                (entry.costumes, entry.online, entry.offline) = (c.costumes, c.online, c.offline);
                (Outcome::Entry(entry, c.notes), size)
            }
            Err(e) => (Outcome::Failed(e), size),
        })
    }

    /// The check in a process of its own ([`one`]).
    async fn check(&self, id: &str, file: &str, bytes: &[u8]) -> Result<Counts, String> {
        let scratch = std::env::temp_dir().join(format!("check-mods-{}-{id}", std::process::id()));
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut child = tokio::process::Command::new(exe)
            .arg("--one")
            .args([self.kind.name, file])
            .args([&self.card, &self.disc, &scratch])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        let work = async {
            // (A child that died early closes it: its exit says so.)
            let _ = stdin.write_all(bytes).await;
            drop(stdin);
            child.wait_with_output().await.map_err(|e| e.to_string())
        };
        let got = tokio::time::timeout(CHECK_TIME, work).await;
        let _ = std::fs::remove_dir_all(&scratch);
        let out = got.map_err(|_| format!("took longer than {} s", CHECK_TIME.as_secs()))??;
        if !out.status.success() {
            return Err(format!("the check stopped with {}", out.status));
        }
        serde_json::from_slice::<Result<Counts, String>>(&out.stdout).map_err(|e| e.to_string())?
    }
}

/// `--one <kind> <file name> <card> <disc> <scratch>`: checks the file on stdin, the answer to stdout.
fn one(args: &[String]) -> Result<(), String> {
    let [kind, file, card, disc, scratch] = args else { return Err("--one takes 5 arguments".into()) };
    // Short of memory, Linux ends a check, not the run.
    #[cfg(target_os = "linux")]
    let _ = std::fs::write("/proc/self/oom_score_adj", "1000");
    let kind = KINDS.iter().find(|k| k.name == kind).ok_or("no such kind")?;
    let bench = Bench { card: card.into(), disc: disc.into(), scratch: scratch.into() };
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::stdin(), &mut bytes).map_err(|e| e.to_string())?;
    let found = (kind.check)(&bench, file, bytes);
    println!("{}", serde_json::to_string(&found).map_err(|e| e.to_string())?);
    Ok(())
}

#[derive(Default)]
struct Args(BTreeMap<String, String>);

impl Args {
    fn read(all: &[String]) -> Result<Args, String> {
        let mut out = BTreeMap::new();
        for pair in all.chunks(2) {
            match pair {
                [k, v] if k.starts_with("--") => out.insert(k[2..].to_owned(), v.clone()),
                _ => return Err(format!("{}: see the top of check_mods/src/main.rs", pair[0])),
            };
        }
        Ok(Args(out))
    }

    fn path(&self, name: &str) -> Option<PathBuf> {
        self.0.get(name).map(PathBuf::from)
    }

    fn number(&self, name: &str, default: usize) -> Result<usize, String> {
        self.0.get(name).map_or(Ok(default), |n| n.parse().map_err(|_| format!("--{name}: not a number")))
    }
}

/// Brings one kind's list up to date.
async fn update(kind: &'static Kind, args: &Args, card: &Path, disc: &Path, basis: &str) -> Result<(), String> {
    let at = Instant::now();
    let lists = args.path("lists").ok_or("--lists?")?;
    let kept = args.path("state");
    if let Some(dir) = &kept {
        std::fs::create_dir_all(dir.join("ready")).map_err(|e| e.to_string())?;
    }
    let (path, state_path) = (lists.join(kind.list), kept.as_ref().map(|d| d.join(kind.list)));
    let seed = args.path("seed").map(|s| s.join(kind.list));
    let (mut list, mut state) = start(&path, state_path.as_deref(), seed.as_deref(), kind.rules, basis);
    let only: Option<BTreeSet<u64>> = args.0.get("ids").map(|ids| ids.split(',').filter_map(|i| i.parse().ok()).collect());

    let mut mods: BTreeMap<u64, ListingItem> = (kind.all)().await?.into_iter().filter_map(|i| Some((i.id.parse().ok()?, i))).collect();
    // (A site that answers with less than it has must not empty the list.)
    if mods.len() * 5 < list.mods.len() * 4 {
        return Err(format!("GameBanana lists {} mods, and {} are known", mods.len(), list.mods.len()));
    }
    list.mods.retain(|id, _| mods.contains_key(id));
    state.mods.retain(|id, _| mods.contains_key(id));
    hide(kind.hidden, &mut mods, &mut list, &mut state);
    let todo: Vec<(u64, ListingItem)> = mods
        .iter()
        .filter(|(id, i)| only.as_ref().map_or_else(|| state.wants(i, **id, basis), |o| o.contains(id)))
        .map(|(id, i)| (*id, i.clone()))
        .collect();
    println!("{}: {} mods, {} to look at", kind.name, mods.len(), todo.len());

    let run = Run { kind, card: card.into(), disc: disc.into(), checks: Semaphore::new(args.number("checks", 2)?.max(1)) };
    let total = todo.len();
    let looks: Vec<_> = todo
        .into_iter()
        .map(|(id, item)| {
            // An entry made with these checks still holds when the mod's file is the same.
            let same = list.mods.get(&id).filter(|_| only.is_none() && state.mods.get(&id).is_some_and(|s| s.basis == basis)).cloned();
            let run = &run;
            async move { (id, run.look(&item, same).await, item) }
        })
        .collect();
    let mut looks = futures::stream::iter(looks).buffer_unordered(args.number("downloads", 4)?.max(1));
    let (mut done, mut bytes, mut failed) = (0, 0, 0);
    let save = |list: &CheckedMods, state: &State| {
        write(&path, &list.write())?;
        match &state_path {
            Some(to) => write(to, &serde_json::to_string(state).map_err(|e| e.to_string())?),
            None => Ok(()),
        }
    };
    while let Some((id, got, item)) = looks.next().await {
        done += 1;
        let line = format!("[{done}/{total} {} s] {id} {}", at.elapsed().as_secs(), item.name);
        match got {
            Ok((Outcome::Entry(e, notes), size)) => {
                bytes += size;
                println!("{line}: {:?} ({} of {} online, {} offline) {}", e.standing(), e.online, e.costumes, e.offline, notes.join("; "));
                state.mods.insert(id, Seen { basis: basis.into(), updated: item.updated, failed: 0 });
                list.mods.insert(id, e);
            }
            Ok((Outcome::Failed(why), size)) => {
                bytes += size;
                failed += 1;
                println!("{line}: THE CHECK FAILED, {why}");
                let before = state.mods.get(&id).filter(|s| s.basis == basis && s.updated == item.updated).map_or(0, |s| s.failed);
                state.mods.insert(id, Seen { basis: basis.into(), updated: item.updated, failed: before + 1 });
                list.mods.remove(&id);
            }
            Err(e) => {
                failed += 1;
                println!("{line}: not checked, {e}");
            }
        }
        if done % 20 == 0 {
            save(&list, &state)?;
        }
    }
    save(&list, &state)?;
    if let Some(dir) = &kept {
        write(&dir.join("ready").join(kind.list), &list.write())?;
    }
    let of = |s: Standing| list.mods.values().filter(|m| m.standing() == s).count();
    println!(
        "{}: {} in the list: {} verified, {} partly, {} offline only, {} unusable; {total} looked at, {failed} of them not checked; {} MB downloaded in {} s",
        kind.name,
        list.mods.len(),
        of(Standing::Verified),
        of(Standing::Partly),
        of(Standing::Offline),
        of(Standing::Unusable),
        bytes >> 20,
        at.elapsed().as_secs()
    );
    Ok(())
}

async fn run(args: &Args) -> Result<(), String> {
    let (card, disc) = match args.path("game") {
        Some(dir) => (game::card(&dir).await?, dir.join("disc")),
        None => (args.path("card").ok_or("--card?")?, args.path("disc").ok_or("--disc?")?),
    };
    if !card.is_file() || !disc.is_dir() {
        return Err("the card or the disc folder isn't there".into());
    }
    if let Some(file) = args.path("file") {
        println!("{}", skins::check_file(&card, disc, &file)?);
        return Ok(());
    }
    let release = &ppo_dolphin_install::pplus_release::pplus_release().version;
    let only = args.0.get("kind");
    let mut failed = Vec::new();
    for kind in KINDS.into_iter().filter(|k| only.is_none_or(|o| k.name == o)) {
        // One kind's trouble doesn't keep the others from theirs.
        if let Err(e) = update(kind, args, &card, &disc, &format!("{} {release}", kind.basis)).await {
            println!("{}: {e}", kind.name);
            failed.push(kind.name);
        }
    }
    if failed.is_empty() { Ok(()) } else { Err(format!("not brought up to date: {}", failed.join(", "))) }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--one") {
        return one(&args[1..]);
    }
    let args = Args::read(&args)?;
    tokio::runtime::Runtime::new().map_err(|e| e.to_string())?.block_on(run(&args))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ppo-check-mods-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn list(rules: u32, updated: u64) -> CheckedMods {
        CheckedMods { v: VERSION, rules, mods: [(7, CheckedMod { file: 70, md5: "m".into(), updated, costumes: 1, online: 1, offline: 0 })].into() }
    }

    fn item(updated: u64) -> ListingItem {
        ListingItem { id: "7".into(), updated, ..Default::default() }
    }

    #[test]
    fn only_new_and_changed_mods_are_looked_at_until_the_checks_change() {
        let mut s = State { mods: [(7, Seen { basis: "a".into(), updated: 5, failed: 0 })].into() };
        assert!(!s.wants(&item(5), 7, "a"));
        assert!(s.wants(&item(5), 8, "a"), "a new one");
        assert!(s.wants(&item(6), 7, "a"), "changed");
        assert!(s.wants(&item(5), 7, "b"), "other checks");
        s.mods.get_mut(&7).unwrap().failed = TRIES - 1;
        assert!(s.wants(&item(5), 7, "a"));
        s.mods.get_mut(&7).unwrap().failed = TRIES;
        assert!(!s.wants(&item(5), 7, "a"), "given up on");
        assert!(s.wants(&item(6), 7, "a"));
    }

    #[test]
    fn a_hidden_mod_is_not_looked_at_until_it_is_shown_again() {
        let site = || BTreeMap::from([(7, item(5)), (8, item(5))]);
        let (mut l, mut mods) = (list(1, 5), site());
        let mut s = State { mods: [(7, Seen { basis: "a".into(), updated: 5, failed: 0 })].into() };
        // 9 is gone from GameBanana.
        hide(&[7, 9], &mut mods, &mut l, &mut s);
        assert_eq!(mods.keys().collect::<Vec<_>>(), [&8]);
        assert_eq!(l.mods, [(7, CheckedMod::hidden())].into());
        assert_ne!(CheckedMod::hidden().standing(), Standing::Verified);

        let mut mods = site();
        hide(&[], &mut mods, &mut l, &mut s);
        assert!(l.mods.is_empty() && mods.contains_key(&7) && s.wants(&item(5), 7, "a"));
    }

    #[test]
    fn a_list_of_other_rules_gives_way_to_the_seed() {
        let d = dir("seed");
        let (path, state, seed) = (d.join("list.json"), d.join("state.json"), d.join("seed.json"));
        std::fs::write(&path, list(1, 5).write()).unwrap();
        std::fs::write(&state, serde_json::to_string(&State { mods: [(7, Seen { basis: "a".into(), updated: 5, failed: 0 })].into() }).unwrap()).unwrap();
        std::fs::write(&seed, list(2, 6).write()).unwrap();

        // The same rules: the state says what it was checked with, whatever this build's checks are.
        let (l, s) = start(&path, Some(&state), Some(&seed), 1, "b");
        assert_eq!(l, list(1, 5));
        assert!(s.wants(&item(5), 7, "b"));
        // New rules: the list that came with them, as it is.
        let (l, s) = start(&path, Some(&state), Some(&seed), 2, "b");
        assert_eq!(l, list(2, 6));
        assert!(!s.wants(&item(6), 7, "b"));
        // None came: everything.
        let (l, s) = start(&path, Some(&state), Some(&seed), 3, "b");
        assert!(l.mods.is_empty() && s.wants(&item(6), 7, "b"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
