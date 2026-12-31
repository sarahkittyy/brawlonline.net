# Profiles of the Skins page

A profile is everything the Skins page can turn on, under a name: skins, texture packs, stages with their stage select
pictures, and each game's music. One is always on; the first is called "Profile 1". A new one has nothing on, which is
the game as it ships.

Code: `launcher/src-tauri/crates/profiles` (`ppo-profiles`), `launcher/src/profiles`, and
`launcher/src/renderer/pages/skins/profiles`.

## 1. What a profile has, and what all of them share

| A profile's own | Shared by all |
|---|---|
| Which skins are on, in which game, and their costume | The downloads: skins, texture packs, stages, songs |
| Which texture packs are on | A skin's name and pictures |
| Each game's stages and stage select pictures | A song's name, volume and loop |
| Each game's songs per stage, and "as shipped" | Playlists |

So a download is on the disk once, and deleting a profile deletes no download. Removing a download that is on in another
profile asks first and names the profile; "remove those that are off" leaves such downloads alone.

No two have the same name: a new, imported, duplicated or renamed one gets a number after it ("Retro (2)").

## 2. Switching (`store.rs`, `setup.rs`)

- The profile that is on is what the libraries say. Its own file, `<userData>/skin-profiles/<id>.json`, is written when
  another goes on, so nothing on the page has to know about profiles to change one.
- `profiles.json` names the one that is being turned on (`switching`) until all libraries are done. If the launcher
  closes halfway, the switch is finished at the next use.
- A choice whose download is gone, or that can't be used any more, is left out.
- A game that is running keeps what it was started with.
- Deleting the profile that is on turns its neighbour on first. The only profile can't be deleted.

## 3. The file (`shared.rs`, `export.rs`, `zip.rs`)

`{"format": "brawl-online-profile", "v": 1, ...}`, either as a `.json` or as the `profile.json` of a `.zip`.

- What came from GameBanana or another host the launcher installs from is a link, with the hash of the skin and of its
  file and its path in the mod.
- What the player added from their own files goes into the zip, or is left out. The pictures they chose are only in a
  zip. The page includes own files unless there are none.
- Only what is on is in it.

Everything in such a file is a stranger's word, so `Shared::checked()` keeps only what the launcher could have written:
hashes, games and layouts it knows, links to the hosts it installs from (a mod's page is made from its number, never
read), names without control characters, and limits on counts and sizes. A zip's entries are read by name into memory with
a limit each and never unpacked by their own paths. The files themselves pass the same checks as any import.

## 4. Importing (`import.rs`)

1. What is here already is found by hash, then by the file's hash, then by its place in the same GameBanana file (a skin
   added by an older launcher has no hash of its file).
2. The rest is fetched, four at a time, each link once, and added turned off.
3. Only then is it turned on: in a new profile, or on top of the one that is on. There the import wins a place both want,
   and what finds no room is reported.

Stopping it before step 3 removes everything it added. What can't be fetched is left out and named; importing the file
again fetches only that. When a mod's file was replaced by its author, the file an install would take is used and the
skin is found in it by its path.

The games' HD textures are only named in the file; the page installs them when they aren't here and their game is.

## 5. The Wii card

The Wii page makes its card of the profile that is on, or of another one picked there (`Profiles::choices_of_other`).
That one isn't turned on for it.

## 6. Tests

`cargo test -p ppo-profiles`, `renderer/pages/skins/profiles/profiles.test.tsx`, and the choices' own tests in the
skins, stages and music crates. `crates/profiles/examples/try_profiles.rs` runs the real endpoints on a copy of a user
data folder.
