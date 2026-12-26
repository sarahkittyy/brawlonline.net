"""Run with embedded Python on Windows from PPOnline after setup_toolchain.py."""
import ctypes as c
import json
from pathlib import Path
import subprocess
import tempfile

bin_dir = next(Path("../../toolchains").glob("kuribo-llvm-*/bin")).resolve()
with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
    p = Path(d)
    src = p/"wrapper.cpp"
    src.write_text(r"""
#include "wii/mm.h"
#include "wii/quick_chat.h"
extern "C" __declspec(dllexport) int chat(unsigned short* buttons,unsigned now,unsigned slots,int flags) {
    static wii::QuickChat q;
    return q.filter(*buttons,now,slots,flags&1,flags&2,flags&4);
}
extern "C" __declspec(dllexport) unsigned keyed(char* out,int kind,const char* key) {
    const wii::Identity id={"test","dummy","RED#1","Red","0.1.0","dev","Project+:fixture",key};
    return wii::encode(out,1024,id,(wii::Request)kind,"192.0.2.1:41001",nullptr,0);
}
extern "C" __declspec(dllexport) unsigned run(char* out,unsigned cap,int k){
    const wii::Identity id={"test","dummy","RED#1","A\"B\n","0.1.0","dev","Project+:fixture"};
    const unsigned char blue[]={0x82,0x61,0x82,0x6b,0x82,0x74,0x82,0x64,0x81,0x94,0x82,0x50};
    return wii::encode(out,cap,id,(wii::Request)k,"192.0.2.1:41001",blue,k==2?12:0);
}
""")
    objs = []
    for f in [src,Path("source/wii/mm.cpp")]:
        obj = p/(f.stem+".obj")
        subprocess.run([bin_dir/"clang.exe","--target=x86_64-pc-windows-msvc","-O2","-Iinclude","-c",f,"-o",obj],check=True)
        objs.append(obj)
    dll=p/"mm.dll"
    subprocess.run([bin_dir/"lld.exe","-flavor","link","/dll","/noentry","/nodefaultlib","/out:"+str(dll),*objs],check=True)
    run=c.CDLL(str(dll)).run
    buf=c.create_string_buffer(1024)
    for k in range(3):
        n=run(buf,1024,k)
        assert n and n==len(buf.value)
        msg=json.loads(buf.value)
        assert msg["netcode"]==2 and msg["engine"]=="wii-native" and msg["platform"]=="wii"
        assert msg["type"]==("hello" if not k else "create-ticket")
        if k:
            assert msg["search"]==dict(mode=k,connectCode=list("ＢＬＵＥ＃１".encode("shift_jis")) if k==2 else [])
            assert msg["user"]["displayName"]=='A"B\n'
        else:
            assert msg["gameAlive"] and "search" not in msg
        assert run(buf,n+1,k)==n
        for size in range(1,n+1):
            buf[size]=b'!'
            assert not run(buf,size,k) and not buf.value and buf[size]==b'!'
    assert not run(buf,1024,3)
    lib=c.CDLL(str(dll))
    key=b"d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
    assert lib.keyed(buf,0,key) and json.loads(buf.value)["chatKey"]==key.decode()
    assert lib.keyed(buf,1,key) and "chatKey" not in json.loads(buf.value)
    for bad in (b"",key[:-1],key+b"0",b"!"*64):
        assert not lib.keyed(buf,0,bad) and not buf.value
    def press(mask,ms=0,flags=5,slots=65535):
        v=c.c_ushort(mask)
        result=lib.chat(c.byref(v),ms,slots,flags)
        return result,v.value
    for i,a in enumerate((8,2,4,1)):
        for j,b in enumerate((8,2,4,1)):
            press(0)
            assert press(a)==press(a)==(-1,0)
            press(0)
            assert press(b,2999)==(4*i+j,0)
    press(0)
    press(8,-100)
    press(0)
    assert press(1,2900)==(-1,0)
    assert press(512,2901)==press(512,2902)==(-1,0)
    for flags in (0,1,4,7):
        for buttons in range(1024):
            assert press(buttons,flags=flags)==(-1,buttons)
    print("PASS hello key isolation, 16 presets, held inputs, wrap timeout, cancel, 4096 pass-throughs")
    print("PASS hello, Unranked, Direct, escaping, bounds, invalid mode")
