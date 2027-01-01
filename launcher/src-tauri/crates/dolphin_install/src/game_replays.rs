//! The replays Project+ itself saves, kept from filling the Brawl save's `collect.vff`.
//!
//! With its Code Menu's "Autosave Replays" ON (the default of the netplay menu Play boots), P+ writes every offline match
//! to `/rp/rp_YYMMDD_HHMM_SS.bin` (10-110 KB) in `collect.vff`, a 14.6 MB volume in the Brawl save that also holds the
//! Stage Builder stages and the album. Brawl's VF library (PrFILE2) gives each new file a short name, RP_261~1, ~2 and so
//! on, and looks through the whole folder for every one it tries. So the game stands still at the end of each match, longer
//! with the square of the replays there are: measured in Dolphin 6 s with 300, 18 s with 440, and for good on a full volume
//! (bug report #1216, on both engines; #48 and #49 were this too). So [`make_room_for_replays`] moves the oldest ones, before
//! a start, into a folder of the player's.
//!
//! The volume, from PrFILE2 and files the game wrote: a 32-byte header ("VFF ", 0xFEFF, 0x0100, then big-endian the file's
//! size and the cluster size / 16), two FAT16 tables (little-endian, each of whole clusters), a root folder of 4096 bytes,
//! and the clusters from number 2 on. Folders are FAT's, with long names.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::brawl_save::brawl_save_dir;
use crate::error::{InstallError, InstallResult};
use crate::fsx;
use crate::sd_card::is_pplus_replay_name;
use ppo_dolphin_base::node_path;

/// With more replays than this, the oldest are moved out (150 cost 1.2 s a match, and an evening adds some)...
pub const MOST_REPLAYS: usize = 100;
/// ...until this many are left.
pub const KEPT_REPLAYS: usize = 50;
/// Also with less than this free (long matches: 50 more must still fit)...
pub const LOW_FREE_BYTES: usize = 5 * 1024 * 1024;
/// ...until this much is free, or no replay is left.
pub const TARGET_FREE_BYTES: usize = 9 * 1024 * 1024;

const COLLECT_VFF: &str = "collect.vff";
/// In the User folder: where P+'s Dolphin keeps replays too.
const REPLAY_DATA: &str = "ReplayData";

const HEADER: usize = 32;
const ROOT_SIZE: usize = 4096;
const ENTRY: usize = 32;
const DELETED: u8 = 0xe5;
const LONG_NAME: u8 = 0x0f;
const DIRECTORY: u8 = 0x10;
/// Clusters from here on are FAT16's reserved, bad and end marks.
const LAST: usize = 0xfff0;

/// A file of a folder: its name, where its entries are in the volume's bytes, and what they say.
struct File {
    name: String,
    entries: Vec<usize>,
    directory: bool,
    cluster: usize,
    size: usize,
}

/// A `collect.vff` in memory. Every read checks its bounds: an unusual file gives `None`, never a wrong change.
struct Vff {
    bytes: Vec<u8>,
    cluster_size: usize,
    fat_size: usize,
    /// One past the last cluster.
    end: usize,
}

impl Vff {
    fn open(bytes: Vec<u8>) -> Option<Self> {
        if bytes.get(..8)? != b"VFF \xfe\xff\x01\x00" {
            return None;
        }
        let size = u32::from_be_bytes(bytes.get(8..12)?.try_into().ok()?) as usize;
        let cluster_size = usize::from(u16::from_be_bytes(bytes.get(12..14)?.try_into().ok()?)) * 16;
        if size != bytes.len() || !cluster_size.is_power_of_two() || cluster_size < 512 {
            return None;
        }
        let clusters = size / cluster_size;
        // Fewer are FAT12, more FAT32; the game's has 28,576.
        if !(4085..65525).contains(&clusters) {
            return None;
        }
        let fat_size = (clusters * 2).next_multiple_of(cluster_size);
        let data = HEADER + 2 * fat_size + ROOT_SIZE;
        let end = 2 + size.checked_sub(data)? / cluster_size;
        Some(Self { bytes, cluster_size, fat_size, end })
    }

    fn next(&self, cluster: usize) -> usize {
        let at = HEADER + cluster * 2;
        usize::from(u16::from_le_bytes([self.bytes[at], self.bytes[at + 1]]))
    }

    fn free_bytes(&self) -> usize {
        (2..self.end).filter(|&c| self.next(c) == 0).count() * self.cluster_size
    }

    fn cluster_at(&self, cluster: usize) -> usize {
        HEADER + 2 * self.fat_size + ROOT_SIZE + (cluster - 2) * self.cluster_size
    }

    /// The clusters of a file. `None`: the chain leaves the volume, meets a free cluster or goes round.
    fn chain(&self, first: usize) -> Option<Vec<usize>> {
        let mut out = Vec::new();
        let mut cluster = first;
        while cluster < LAST {
            if !(2..self.end).contains(&cluster) || out.len() >= self.end {
                return None;
            }
            out.push(cluster);
            cluster = self.next(cluster);
        }
        Some(out)
    }

    /// The files in a folder's pieces (start, length), in the folder's order.
    fn files(&self, pieces: &[(usize, usize)]) -> Vec<File> {
        let mut out = Vec::new();
        let mut long: Vec<(usize, [u16; 13])> = Vec::new();
        for at in pieces.iter().flat_map(|&(start, len)| (start..start + len).step_by(ENTRY)) {
            let e = &self.bytes[at..at + ENTRY];
            if e[0] == 0 {
                break;
            }
            if e[0] == DELETED {
                long.clear();
                continue;
            }
            if e[11] & 0x3f == LONG_NAME {
                let units = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30].map(|i| u16::from_le_bytes([e[i], e[i + 1]]));
                long.push((at, units));
                continue;
            }
            // (The parts of a long name stand last part first.)
            let units: Vec<u16> = long.iter().rev().flat_map(|(_, units)| *units).take_while(|&u| u != 0).collect();
            let mut entries: Vec<usize> = long.drain(..).map(|(at, _)| at).collect();
            entries.push(at);
            let short = |from: usize, to: usize| String::from_utf8_lossy(&e[from..to]).trim_end().to_owned();
            let name = match (units.is_empty(), short(8, 11)) {
                (false, _) => String::from_utf16_lossy(&units),
                (true, extension) if extension.is_empty() => short(0, 8),
                (true, extension) => format!("{}.{extension}", short(0, 8)),
            };
            out.push(File {
                name,
                entries,
                directory: e[11] & DIRECTORY != 0,
                cluster: usize::from(u16::from_le_bytes([e[26], e[27]])),
                size: u32::from_le_bytes([e[28], e[29], e[30], e[31]]) as usize,
            });
        }
        out
    }

    /// The pieces of the folder the replays are in, none when there is no such folder.
    fn replay_folder(&self) -> Option<Vec<(usize, usize)>> {
        let root = self.files(&[(HEADER + 2 * self.fat_size, ROOT_SIZE)]);
        let Some(folder) = root.iter().find(|f| f.directory && f.name.eq_ignore_ascii_case("rp")) else {
            return Some(Vec::new());
        };
        Some(self.chain(folder.cluster)?.into_iter().map(|c| (self.cluster_at(c), self.cluster_size)).collect())
    }

    /// Closes the gaps deleted files left in a folder: the game looks through those too, for every name it tries.
    fn close_gaps(&mut self, pieces: &[(usize, usize)]) {
        let places: Vec<usize> = pieces.iter().flat_map(|&(start, len)| (start..start + len).step_by(ENTRY)).collect();
        let used = places.iter().take_while(|&&at| self.bytes[at] != 0);
        let kept: Vec<u8> = used.filter(|&&at| self.bytes[at] != DELETED).flat_map(|&at| self.bytes[at..at + ENTRY].to_vec()).collect();
        for (i, at) in places.into_iter().enumerate() {
            match kept.get(i * ENTRY..(i + 1) * ENTRY) {
                Some(entry) => self.bytes[at..at + ENTRY].copy_from_slice(entry),
                None => self.bytes[at..at + ENTRY].fill(0),
            }
        }
    }

    /// Takes `file` out of the volume and returns what it held. `None`, and nothing changed, when its clusters do not fit
    /// its size.
    fn take(&mut self, file: &File) -> Option<Vec<u8>> {
        let chain = if file.size == 0 && file.cluster == 0 { Vec::new() } else { self.chain(file.cluster)? };
        let mut data = Vec::with_capacity(chain.len() * self.cluster_size);
        for &c in &chain {
            data.extend_from_slice(&self.bytes[self.cluster_at(c)..][..self.cluster_size]);
        }
        if data.len() < file.size {
            return None;
        }
        data.truncate(file.size);
        for c in chain {
            for fat in [HEADER, HEADER + self.fat_size] {
                self.bytes[fat + c * 2..][..2].fill(0);
            }
        }
        for &at in &file.entries {
            self.bytes[at] = DELETED;
        }
        Some(data)
    }
}

/// What [`make_room_for_replays`] moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovedReplays {
    pub moved: usize,
    pub left: usize,
    pub to: String,
    pub free_bytes: usize,
}

/// Before a game starts on the save in `nand_root`: when its `collect.vff` has too many of P+'s replays, or is nearly full, the oldest go to
/// `<user_folder>/ReplayData`, as files. Nothing else in it changes, and with enough space it is only read. `None`: nothing
/// to do (also no such file, or not one the game made). Run while no game uses the save.
pub async fn make_room_for_replays(user_folder: &str, nand_root: &str) -> InstallResult<Option<MovedReplays>> {
    let file = node_path::join(&[&brawl_save_dir(nand_root), COLLECT_VFF]);
    if !fsx::exists(&file).await {
        return Ok(None);
    }
    let Some(mut vff) = Vff::open(fsx::read_file(&file).await?) else {
        return Ok(None);
    };
    let damaged = || InstallError::new(format!("{file} is damaged; its replays stay in it"));
    let to = node_path::join(&[user_folder, REPLAY_DATA]);
    let folder = vff.replay_folder().ok_or_else(damaged)?;
    // In the folder's order, the one they were made in: a clock that starts anew at each boot gives names of 2000.
    let replays: Vec<File> = vff.files(&folder).into_iter().filter(|f| !f.directory && is_pplus_replay_name(&f.name)).collect();
    if replays.len() <= MOST_REPLAYS && vff.free_bytes() >= LOW_FREE_BYTES {
        return Ok(None);
    }
    let mut moved = 0;
    for replay in &replays {
        if replays.len() - moved <= KEPT_REPLAYS && vff.free_bytes() >= TARGET_FREE_BYTES {
            break;
        }
        let data = vff.take(replay).ok_or_else(damaged)?;
        if moved == 0 {
            fsx::mkdir_p(&to).await?;
        }
        keep(&to, &replay.name, &data).await?;
        moved += 1;
    }
    if moved == 0 {
        return Ok(None);
    }
    vff.close_gaps(&folder);
    // Written whole beside it, then renamed over it: only now are the replays gone from the save.
    let temp = format!("{file}.writing");
    fsx::write_file(&temp, &vff.bytes).await?;
    fsx::rename(&temp, &file).await?;
    Ok(Some(MovedReplays { moved, left: replays.len() - moved, to, free_bytes: vff.free_bytes() }))
}

/// Writes a replay into `folder`. Another one may have its name (a game whose clock starts anew at each boot): then
/// `name-1.bin`, and so on; the same replay (an earlier try that failed after this) is not written twice.
async fn keep(folder: &str, name: &str, data: &[u8]) -> InstallResult<()> {
    let stem = &name[..name.len() - ".bin".len()];
    let mut file = node_path::join(&[folder, name]);
    let mut n = 0;
    while fsx::exists(&file).await {
        if fsx::read_file(&file).await? == data {
            return Ok(());
        }
        n += 1;
        file = node_path::join(&[folder, &format!("{stem}-{n}.bin")]);
    }
    fsx::write_file(&file, data).await
}
