# brawlonline.net

P+ Rollback + servers.

https://brawlonline.net

# Building

```sh
git submodule update --init --recursive

# Dolphin (Windows, in a VS 2022 Developer PowerShell)
cd dolphin
cmake --preset ninja-release-x64
cmake --build --preset ninja-build-release-x64
cd ..

# Game plugin (needs GNU make and sh)
python tools/gamecode/setup_toolchain.py
cd game-code
./build.sh   # make
cd ..

# Launcher (Windows; Linux: node src-tauri/packaging/linux/package.mjs --build,
# macOS: src-tauri/packaging/mac/package.sh <out dir>)
cd launcher
npm ci
npm run stage:plugin
npm run package:win
cd ..

# Server
cd server
cargo build --release
```

# Credits

Brawl Online started as a fork of [Brawlback](https://github.com/Brawlback-Team), the rollback
project for Brawl and its mods. Thank you to everyone who built it:

- [WhiteTPoison](https://github.com/WhiteTPoison): Brawlback's lead, most of its game code and
  shared code, and its Project+ Dolphin
- [PiNE](https://github.com/FaultyPine): the first Brawl rollback prototype (2021) and much of
  Brawlback's Dolphin code
- [Kapedani](https://github.com/ilazoja)
- [barzamin](https://github.com/barzamin)
- [Believer1](https://github.com/Believer1)
- [blasphemetheus](https://github.com/blasphemetheus)
- [eliasreid](https://github.com/eliasreid)
- [pdeblois](https://github.com/pdeblois)
- [rapito](https://github.com/rapito)
- [WHellhaus](https://github.com/WHellhaus)

Thanks to:

- [kalomaze](https://github.com/kalomaze): recomp help
- [Bella](https://github.com/AlephZeroChill): optimization PRs

Also built on:

- [Nyx](https://github.com/NyxTheShield)'s fork of Brawlback's Project+ Dolphin (its rollback work,
  and the NAND journal we ported, which came from Orca by YouGame)
- [Syriinge](https://github.com/Sammi-Husky/Syriinge) by Sammi Husky, which Brawlback's game code
  is based on
- [GekkoNet](https://github.com/HeatXD/GekkoNet) by HeatXD
- [EmissaryRecomp](https://github.com/kalomaze/EmissaryRecomp) by kalomaze, a fork of
  [BrawlRecompiled](https://github.com/josiahg2502-glitch/BrawlRecompiled) by JosiahG, which is
  built on [WiiCompiled](https://github.com/patchzyy/Wiicompiled) by patchzyy
- [Slippi Launcher](https://github.com/project-slippi/slippi-launcher) by Project Slippi: our
  launcher is a fork of it
- [Dolphin](https://github.com/dolphin-emu/dolphin)
- [Project+](https://projectplusgame.com) by the Project+ Development Team
- [vBrawl](https://github.com/djpvstv/vBrawl) by djpvstv
- [Hero88go](https://github.com/Hero88go) and [Seimy](https://github.com/seiiimy/brawl-online-wii) for the base Wii port

The licenses and what came from where are in [NOTICE](NOTICE) and the NOTICE files it lists.
