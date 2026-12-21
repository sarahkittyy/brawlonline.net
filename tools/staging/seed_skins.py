"""Seeds a staging server's skin catalog (docs/design/skins-sync.md) with GameBanana skins.

    python tools/staging/seed_skins.py [--stage NAME]                  # after `staging.py server up`
    python tools/staging/seed_skins.py --stage skins --fighters 7,19 --per 4
    python tools/staging/seed_skins.py gb:247084 https://gamebanana.com/mods/123456
    python tools/staging/seed_skins.py --bundles <dir>                 # bundles made before

1. Sources: the ones given, else the most downloaded GameBanana costume mods of each `--fighters`
   (Masquerade ids; Mario, Fox, Marth, Falco and Meta Knight by default), `--per` each.
2. The packaging tool (`brawl-pack`, launcher crate ppo-skins) fetches each, checks every costume
   in it against a P+ card and the disc and writes a bundle for each one that is safe online.
3. The bundles become a catalog export (`pp-admin skins export`'s format) with their files by hash,
   in `<stage>/skins-seed/`, which `staging.py server admin skins import` puts on the catalog: the
   same path a staging catalog takes to prod (export, then import there).
4. `--requests N`: N of the sources that gave no safe costume become open requests, for the admins'
   Requests view.

Running it again adds what is new; entries already listed are skipped. Network: GameBanana only.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
EXE = ".exe" if os.name == "nt" else ""
PSQL = ROOT / "run" / "postgres-portable" / "pgsql" / "bin" / f"psql{EXE}"
TEMPLATE = ROOT / "run" / "template-user"
GB_API = "https://gamebanana.com/apiv11"
# launcher crates/skins/src/listing.rs gamebanana_category: Masquerade id -> GameBanana category.
GB_CATEGORY = {0: 10133, 7: 10140, 17: 10156, 19: 10158, 22: 10151, 2: 10135, 9: 10157, 10: 10159,
               13: 10142, 15: 10145, 20: 10162, 21: 10147, 33: 10148, 36: 10165, 37: 10166, 38: 10167}
DEFAULT_FIGHTERS = [0, 7, 17, 19, 22]
EXPORT_VERSION = 1


def stage_dir(name: str | None) -> Path:
    return ROOT / "run" / ("staging" if not name else f"staging-{name}")


def gamebanana_top(fighter: int, n: int) -> list[str]:
    cat = GB_CATEGORY.get(fighter)
    if cat is None:
        raise SystemExit(f"no GameBanana category for fighter {fighter} (see listing.rs)")
    url = (f"{GB_API}/Mod/Index?_nPage=1&_nPerpage={max(n, 1) * 2}"
           f"&_aFilters%5BGeneric_Category%5D={cat}&_sSort=Generic_MostDownloaded")
    req = urllib.request.Request(url, headers={"User-Agent": "brawl-online-staging-seed"})
    with urllib.request.urlopen(req, timeout=30) as r:
        data = json.load(r)
    ids = [rec["_idRow"] for rec in data.get("_aRecords", []) if rec.get("_sModelName") == "Mod"]
    return [f"gb:{i}" for i in ids[:n]]


def default_disc() -> str | None:
    ini = TEMPLATE / "Config" / "Dolphin.ini"
    try:
        for line in ini.read_text(encoding="utf-8", errors="replace").splitlines():
            if line.strip().startswith("DefaultISO"):
                p = line.split("=", 1)[1].strip()
                return p if Path(p).exists() else None
    except OSError:
        pass
    return None


def brawl_pack_exe(given: str | None) -> Path:
    if given:
        return Path(given)
    src = ROOT / "launcher" / "src-tauri"
    target = Path(os.environ.get("CARGO_TARGET_DIR") or src / "target")
    # Release: packing (LZ77) and reading archives take about a third of a debug build's time.
    print("building brawl-pack ...", flush=True)
    subprocess.run(["cargo", "build", "--release", "-p", "ppo-skins", "--bin", "brawl-pack"], cwd=src, check=True)
    return target / "release" / f"brawl-pack{EXE}"


def pack(exe: Path, sources: list[str], out: Path, card: Path, disc: str | None, tool: str | None) -> list[dict]:
    out.mkdir(parents=True, exist_ok=True)
    cmd = [str(exe), *sources, "--card", str(card), "--out", str(out)]
    if disc:
        cmd += ["--disc", disc]
        if tool:
            cmd += ["--dolphin-tool", tool]
    t = time.time()
    subprocess.run(cmd, check=False)
    print(f"packed in {time.time() - t:.1f} s", flush=True)
    try:
        return json.loads((out / "report.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return []


def read_bundle(path: Path) -> tuple[dict, dict[str, bytes]]:
    """bundle.json and the files it names (each checked against its sha256 and size)."""
    with zipfile.ZipFile(path) as z:
        manifest = json.loads(z.read("bundle.json"))
        files = {}
        for role, f in manifest.get("files", {}).items():
            data = z.read(f["name"])
            if hashlib.sha256(data).hexdigest() != f["sha256"] or len(data) != f["size"]:
                raise SystemExit(f"{path.name}: its {role} is not the file bundle.json lists")
            files[f["sha256"]] = data
    return manifest, files


def to_export(bundles: list[Path], files_dir: Path) -> dict:
    files_dir.mkdir(parents=True, exist_ok=True)
    now_ms = int(time.time() * 1000)
    skins = []
    for i, b in enumerate(sorted(bundles), start=1):
        manifest, files = read_bundle(b)
        for sha, data in files.items():
            (files_dir / sha).write_bytes(data)
        skins.append({"id": i, "status": "ok", "addedAt": now_ms, "manifest": manifest})
        print(f"  {i:3}  fighter {manifest['fighter']:2} slot {manifest['baseSlot']:2}  "
              f"{manifest['name']}  ({manifest['files']['costume']['size']:,} bytes)")
    return {"v": EXPORT_VERSION, "exportedAt": now_ms, "skins": skins}


def psql(cfg: dict, sql: str) -> str:
    with tempfile.NamedTemporaryFile("w", suffix=".sql", delete=False, encoding="utf-8") as f:
        f.write(sql)
        path = f.name
    try:
        out = subprocess.run(
            [str(PSQL), "-h", "127.0.0.1", "-p", str(cfg["pg_port"]), "-U", "pp", "-d", "brawl_staging",
             "-v", "ON_ERROR_STOP=1", "-q", "-A", "-t", "-w", "-f", path],
            env=dict(os.environ, PGPASSWORD=cfg["pg_password"]), capture_output=True, text=True, timeout=120)
    finally:
        os.unlink(path)
    if out.returncode != 0:
        raise SystemExit(f"psql failed:\n{out.stderr}")
    return out.stdout


def source_key(source) -> str | None:
    """brawl-pack's report gives a source as {kind, modId, fileId} (or a link / file as a string)."""
    if isinstance(source, dict):
        if source.get("kind") == "gamebanana" and source.get("modId"):
            return f"gb:{source['modId']}"
        return source.get("url") or source.get("path")
    return source


def gb_url(source: str) -> str:
    return f"https://gamebanana.com/mods/{source[3:]}" if source.startswith("gb:") else source


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("sources", nargs="*", help="gb:<id>, GameBanana / Brawl Mart links, files")
    ap.add_argument("--stage", help="the staging stage (staging.py --stage); the first one by default")
    ap.add_argument("--fighters", default=",".join(map(str, DEFAULT_FIGHTERS)), help="Masquerade ids")
    ap.add_argument("--per", type=int, default=3, help="GameBanana mods per fighter")
    ap.add_argument("--bundles", help="use the bundles in this folder instead of packing")
    ap.add_argument("--card", default=str(TEMPLATE / "Wii" / "sd.raw"), help="a P+ card (sd.raw)")
    ap.add_argument("--disc", default=None, help="the Brawl disc (default: the harness template's)")
    ap.add_argument("--dolphin-tool", default=None, help="DolphinTool, to read a disc image")
    ap.add_argument("--brawl-pack", default=None, help="a built brawl-pack (else cargo builds it)")
    ap.add_argument("--requests", type=int, default=2, help="sources without a safe costume made open requests")
    ap.add_argument("--no-import", action="store_true", help="only write the export")
    a = ap.parse_args()

    stage = stage_dir(a.stage)
    seed = stage / "skins-seed"
    report: list[dict] = []
    sources = list(a.sources)
    if a.bundles:
        bundle_dir = Path(a.bundles)
        if (bundle_dir / "report.json").is_file():
            report = json.loads((bundle_dir / "report.json").read_text(encoding="utf-8"))
    else:
        if not sources:
            for f in (int(x) for x in a.fighters.split(",") if x.strip()):
                sources += gamebanana_top(f, a.per)
        print("sources:", " ".join(sources), flush=True)
        bundle_dir = seed / "bundles"
        disc = a.disc or default_disc()
        tool = a.dolphin_tool
        if disc and not tool and not Path(disc).is_dir():
            found = sorted((ROOT / "dolphin" / "build").glob(f"**/Binaries/DolphinTool{EXE}"))
            tool = str(found[0]) if found else None
            if not tool:
                print("no DolphinTool built here (--dolphin-tool): stock costumes the card leaves to the disc "
                      "can't be read, so skins of those slots stay offline only", flush=True)
        report = pack(brawl_pack_exe(a.brawl_pack), sources, bundle_dir, Path(a.card), disc, tool)
    bundles = sorted(bundle_dir.glob("*.bundle"))
    if not bundles:
        print("no bundles: nothing was safe online (see report.json)")
    export = to_export(bundles, seed / "files")
    out = seed / "catalog-seed.json"
    out.write_text(json.dumps(export, indent=1), encoding="utf-8")
    total = sum(s["manifest"]["files"]["costume"]["size"] for s in export["skins"])
    print(f"{len(export['skins'])} skins, costumes {total:,} bytes in all -> {out}")
    if a.no_import:
        return 0
    staging = [sys.executable, str(ROOT / "tools" / "staging" / "staging.py"), *(["--stage", a.stage] if a.stage else [])]
    if export["skins"]:
        subprocess.run([*staging, "server", "admin", "skins", "import", str(out), "--files", str(seed / "files")],
                       check=True)
    # Sources that gave nothing safe: open requests.
    packed = {source_key(r.get("source")) for r in report if r.get("bundle")}
    unsafe = [s for s in dict.fromkeys(source_key(r.get("source")) for r in report) if s and s not in packed]
    if a.requests and unsafe:
        cfg = json.loads((stage / "config.json").read_text())
        rows = ",".join(f"('{gb_url(s)}')" for s in unsafe[:a.requests] if "'" not in s)
        if rows:
            psql(cfg, f"INSERT INTO skin_requests (url) VALUES {rows} ON CONFLICT (url) DO NOTHING;")
            print(f"open requests: {', '.join(gb_url(s) for s in unsafe[:a.requests])}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
