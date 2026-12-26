"""The Wii's input exchange for 3 and 4 players against the PC client's own GekkoNet (Sarah's copy at the release, 41240e3622081c7bf3190ba360336395034ffae8), as in
GameplaySession.cpp. Needs g++ (msys64/mingw64) and C:/BrawlLab/native."""
import concurrent.futures,os,pathlib,subprocess,sys,tarfile,tempfile,io
P=pathlib.Path; ROOT=P(__file__).resolve().parents[1]; GXX=P("C:/msys64/mingw64/bin/g++.exe")
os.environ["PATH"]=str(GXX.parent)+os.pathsep+os.environ["PATH"]
sub="dolphin/Source/Core/Core/Brawlback/include/gekkonet/GekkoLib"
with tempfile.TemporaryDirectory(prefix="gekko-mesh-") as tmp:
    tmp=P(tmp); tarfile.open(fileobj=io.BytesIO(subprocess.run(["git","-C","C:/BrawlLab/native","archive","41240e3622081c7bf3190ba360336395034ffae8",sub],check=True,capture_output=True).stdout)).extractall(tmp,filter="data")
    lib=tmp/sub; log=tmp/"Common/Logging/Log.h"; log.parent.mkdir(parents=True); log.write_text("#define INFO_LOG_FMT(...)\n#define WARN_LOG_FMT(...)\n")
    # The library's clock is ours: a match takes as long as it needs, and the same seed plays the same match.
    clock=tmp/"clock.h"; clock.write_text("#pragma once\n#include <chrono>\nextern long long virtualMs;\nnamespace std { namespace chrono { struct VirtualClock { using duration=milliseconds; using rep=duration::rep; using period=duration::period; using time_point=std::chrono::time_point<VirtualClock>; static time_point now() { return time_point(milliseconds(virtualMs)); } }; } }\n#define steady_clock VirtualClock\n")
    flags=[GXX,"-std=c++20","-O2","-w","-DGEKKONET_STATIC","-DGEKKONET_NO_ASIO","-I"+str(ROOT/"include"),"-I"+str(tmp),"-I"+str(lib/"include"),"-I"+str(lib/"include/private"),"-I"+str(lib/"thirdparty")]
    def unit(src):
        obj=tmp/(src.stem+".o"); subprocess.run([*flags,*(["-include",str(clock)] if lib in src.parents else []),"-c",str(src),"-o",str(obj)],check=True); return obj
    with concurrent.futures.ThreadPoolExecutor(3) as pool: objs=[*pool.map(unit,[*sorted((lib/"src").glob("*.cpp")),ROOT/"tests/gekko_mesh.cpp",*(ROOT/f"source/wii/{n}.cpp" for n in("mesh","link","udp"))])]
    exe=tmp/"mesh.exe"; subprocess.run([GXX,"-static",*map(str,objs),"-o",str(exe)],check=True)
    # Every match is decided by its seed, so they are shared out: 126 a round, 4 processes at idle priority.
    rounds=sys.argv[1] if len(sys.argv)>1 else "20"; N=4
    runs=[subprocess.Popen([exe,rounds,str(i),str(N)],stdout=open(tmp/f"out{i}.txt","w"),creationflags=0x40) for i in range(N)]; bad=0
    try:
        for i,r in enumerate(runs):
            bad|=r.wait(timeout=900)
            print(f"share {i+1} of {N}:",*[x for x in (tmp/f"out{i}.txt").read_text().splitlines() if x.startswith(("PASS","FAIL"))],sep="\n  ",flush=True)
    finally:
        for r in runs: r.poll() is None and r.kill()
    sys.exit(1 if bad else 0)
