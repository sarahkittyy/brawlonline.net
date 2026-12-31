"""Compile Wii sources and a test main on this PC (64-bit host, clang from the toolchain, no C library)."""
import ctypes,subprocess,tempfile,atexit,shutil
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]; BIN=next((ROOT/"../../toolchains").resolve().glob("kuribo-llvm-*/bin"))
def dll(name,wrapper,sources,defs=(),inc=()):
    d=Path(tempfile.mkdtemp(prefix="wii-host-")); atexit.register(shutil.rmtree,d,True); w=d/(name+"_w.cpp")
    w.write_text('#define EXPORT extern "C" __declspec(dllexport)\nextern "C" int _fltused=0;\n'
        'extern "C" void* memcpy(void* d,const void* s,size_t n){char* a=(char*)d;const char* b=(const char*)s;while(n--)*a++=*b++;return d;}\n'
        'extern "C" void* memset(void* d,int c,size_t n){char* a=(char*)d;while(n--)*a++=(char)c;return d;}\n'.replace("size_t","__SIZE_TYPE__")+wrapper,encoding="utf8"); objs=[]
    for f in [w,*[ROOT/s for s in sources]]:
        o=d/(Path(f).stem+".obj"); x=["-x","c"] if str(f).endswith(".c") else ["-std=c++17","-fno-rtti"]
        subprocess.run([BIN/"clang.exe","--target=x86_64-pc-windows-msvc",*x,"-O1","-fno-stack-protector","-mno-stack-arg-probe","-fno-builtin-memcpy","-fno-builtin-memset","-Wno-everything","-DWII_HOST_TEST=1",*["-D"+k for k in defs],"-I"+str(ROOT/"include"),*["-I"+str(i) for i in inc],"-c",f,"-o",o],check=True); objs.append(o)
    out=d/(name+".dll"); subprocess.run([BIN/"lld.exe","-flavor","link","/dll","/noentry","/nodefaultlib","/out:"+str(out),*objs],check=True); return ctypes.CDLL(str(out))
