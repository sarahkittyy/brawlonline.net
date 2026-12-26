"""Run the official Wii card in a disposable stock Dolphin profile."""
from pathlib import Path
import argparse, os, shutil, subprocess
from prepare_dolphin_wii import patch_sd, fat32, game_key, wii_files

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("image",type=Path)
    parser.add_argument("output",type=Path)
    parser.add_argument("--press",action="store_true")
    parser.add_argument("--installed",action="store_true",help="Check existing REL against PPHARNESS_PLUGIN without injecting it")
    parser.add_argument("--baseline",action="store_true",help="Boot the untouched official card without PPOnline")
    parser.add_argument("--seconds",type=int,default=50)
    args=parser.parse_args()
    exe=Path(os.environ["BO_STOCK_DOLPHIN"]).resolve(strict=True)
    disc=Path(os.environ["PPHARNESS_ISO"]).resolve(strict=True)
    plugin=None if args.baseline else Path(os.environ["PPHARNESS_PLUGIN"]).resolve(strict=True)
    with disc.open("rb") as f:
        if f.read(8) not in (b"RSBE01\x00\x01",b"RSBE01\x00\x02"):
            raise ValueError("Expected Brawl NTSC-U Rev 1 or 2")
    output=args.output.resolve()
    output.mkdir(parents=True,exist_ok=False)
    user=output/"user"
    config=user/"Config"
    config.mkdir(parents=True)
    raw=output/"sd.raw"
    shutil.copyfile(args.image,raw)
    app=user/"boot.dol"
    with raw.open("rb") as f:
        card=fat32.Fat32(f)
        app.write_bytes(wii_files(card)[0])
        if args.installed:
            if not plugin or card.read_file("/Project+/pf/plugins/PPOnline.rel")!=plugin.read_bytes():
                raise ValueError("Installed game module differs from expected build")
        elif card.lookup("/Project+/pf/plugins/PPOnline.rel"):
            raise ValueError("Use a clean image without the online plugin")
    if plugin and not args.installed:
        patch_sd.patch_image(raw,[(plugin.read_bytes(),"/Project+/pf/plugins/PPOnline.rel")])
    print("Local Wii key",game_key(app,raw),flush=True)
    (config/"Dolphin.ini").write_text(f"""[General]
WiiSDCardPath = {raw}
[Core]
DefaultISO = {disc}
MMU = True
WiiSDCard = True
WiiSDCardAllowWrites = False
WiiSDCardEnableFolderSync = False
CPUThread = False
GFXBackend = D3D
[DSP]
Volume = 0
[Input]
BackgroundInput = True
[Interface]
ConfirmStop = False
UsePanicHandlers = False
[Analytics]
Enabled = False
PermissionAsked = True
""")
    (config/"Logger.ini").write_text("[Options]\nWriteToFile = True\nVerbosity = 4\n[Logs]\nOSREPORT = True\nOSREPORT_HLE = True\nMASTER = True\nPOWERPC = True\n")
    if args.press:
        (config/"GCPadNew.ini").write_text("[GCPad1]\nDevice = DInput/0/Keyboard Mouse\nButtons/A = timer(2)\n")
    runner=Path(__file__).with_name("scene_hidden.ps1")
    subprocess.run(["powershell.exe","-NoProfile","-File",runner,"-Exe",exe,
                    "-Args",f'-b -u "{user}" -e "{app}"',"-Seconds",str(args.seconds),
                    "-ShotEvery","10","-ShotDir",output],check=True)
    text=(user/"Logs/dolphin.log").read_text(errors="replace")
    if args.baseline:
        if "[PPOnline]" in text or "[Syringe] Loading Plugins" not in text:
            raise SystemExit("Invalid disc baseline")
        print("Stock disc boot without plugin. Unresolved accesses",text.count("Warning: Unable to resolve"))
        return
    marker="[PPOnline]" if args.installed else "[BO-Wii] missing loopback fixture"
    if marker not in text or any(t in text for t in
            ("Invalid read","Invalid write","Unhandled Exception")):
        raise SystemExit("Wii plugin startup not verified, inspect screenshots and guest log")
    print("Wii plugin startup verified, no test credentials loaded")
    if "Warning: Unable to resolve" in text:
        raise SystemExit("Memory warnings during disc boot. Inspect guest log before release.")

if __name__=="__main__":
    main()
