"""Build the vendored PC library with only Dolphin logging stubbed out."""
import concurrent.futures, pathlib, subprocess, tempfile, sys
P=pathlib.Path
lib=P("../../dolphin/Source/Core/Core/Brawlback/include/gekkonet/GekkoLib").resolve()
with tempfile.TemporaryDirectory() as tmp:
    tmp=P(tmp)
    header=tmp/"Common/Logging/Log.h"
    header.parent.mkdir(parents=True)
    header.write_text("#define INFO_LOG_FMT(...)\n#define WARN_LOG_FMT(...)\n")
    flags=["g++","-std=c++20","-DGEKKONET_STATIC","-DGEKKONET_NO_ASIO","-Iinclude",
           "-I"+str(tmp),"-I"+str(lib/"include"),"-I"+str(lib/"include/private"),"-I"+str(lib/"thirdparty")]
    def compile_unit(src):
        obj=tmp/(src.stem+".o")
        subprocess.run([*flags,"-c",src,"-o",obj],check=True)
        return obj
    sources=[*sorted((lib/"src").glob("*.cpp")),P("tests/gekko_main.cpp"),P("source/wii/link.cpp"),P("source/wii/udp.cpp")]
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        objs=list(pool.map(compile_unit,sources))
    exe=tmp/"verify.exe"
    subprocess.run(["g++",*objs,"-o",exe],check=True)
    matrix="--matrix" in sys.argv
    subprocess.run([exe,"256" if matrix else "1"],check=True,timeout=600 if matrix else 20)
