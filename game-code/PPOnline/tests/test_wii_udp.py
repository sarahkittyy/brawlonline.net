"""Windows host test. The C++ transport calls Python-backed IPv4 sockets on loopback."""
import ctypes as c
import socket
import subprocess
import tempfile
from pathlib import Path

bin_dir = next(Path("../../toolchains").glob("kuribo-llvm-*/bin")).resolve()
with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
    p = Path(d)
    src = p/"driver.cpp"
    src.write_text(r"""
#include "wii/udp.h"
using namespace wii;
static Transport transport;
struct Host {
    int (*open)(unsigned);
    int (*send)(unsigned,unsigned,const void*,unsigned);
    int (*recv)(Endpoint*,void*,unsigned);
    void (*close)();
    bool bindPort(unsigned short port) { return open(port); }
    int write(Endpoint e,const void* b,unsigned n){return send(e.ip,e.port,b,n);}
    int read(Endpoint& e,void* b,unsigned n){return recv(&e,b,n);}
    void closePort(){close();}
};
extern "C" __declspec(dllexport) int drive(Host* h,unsigned op,unsigned port,void* buf,unsigned n) {
    Endpoint addr={0x7f000001,(unsigned short)port};
    switch(op) {
    case 0: transport.server=addr; transport.port=(unsigned short)n; transport.set(Opening); break;
    case 1: return transport.step(*h);
    case 2: return transport.send(buf,n);
    case 3: return transport.handoff(addr);
    case 4: if (auto q=transport.receive()) {
        if(q->size>n) return -1;
        for(unsigned i=0;i<q->size;i++) ((char*)buf)[i]=q->bytes[i];
        int count=q->size; transport.release(); return count;
    } return 0;
    case 5: transport.stop=1; break;
    }
    return transport.state();
}
""")
    objs = []
    for f in [src, Path("source/wii/udp.cpp")]:
        obj=p/(f.stem+".obj")
        subprocess.run([bin_dir/"clang.exe","--target=x86_64-pc-windows-msvc","-O2","-Iinclude","-c",f,"-o",obj],check=True)
        objs.append(obj)
    dll=p/"test.dll"
    subprocess.run([bin_dir/"lld.exe","-flavor","link","/dll","/noentry","/nodefaultlib","/out:"+str(dll),*objs],check=True)
    drive=c.CDLL(str(dll)).drive
    I,P=c.c_int,c.c_void_p
    class Address(c.Structure):
        _fields_=[("ip",c.c_uint),("port",c.c_ushort)]
    class Backend(c.Structure):
        _fields_=[("start",c.CFUNCTYPE(I,I)),("send",c.CFUNCTYPE(I,I,I,P,I)),
                  ("read",c.CFUNCTYPE(I,c.POINTER(Address),P,I)),("close",c.CFUNCTYPE(None))]
    loop="127.0.0.1"
    def udp():
        s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)
        s.settimeout(1)
        s.bind((loop,0))
        return s
    with udp() as server, udp() as peer, udp() as stranger, udp() as local:
        local.setblocking(False)
        addr=local.getsockname()
        def read(src,b,n):
            try: data,(ip,port)=local.recvfrom(n)
            except BlockingIOError: return 0
            src[0]=Address(int.from_bytes(socket.inet_aton(ip),"big"),port)
            c.memmove(b,data,len(data))
            return len(data)
        def send(ip,port,b,n):
            return local.sendto(c.string_at(b,n),(socket.inet_ntoa(ip.to_bytes(4,"big")),port))
        callbacks=(lambda port: int(port==addr[1]), send, read, local.close)
        host=Backend(*(kind(fn) for (_,kind),fn in zip(Backend._fields_,callbacks)))
        def run(op,port=0,data=None,n=0):
            return drive(c.byref(host),op,port,data,n)
        def receive():
            b=c.create_string_buffer(1472)
            size=run(4,0,b,len(b))
            return b.raw[:size]
        mm=server.getsockname()[1]
        rival=peer.getsockname()[1]
        run(0,mm,None,addr[1])
        assert run(1)
        assert not run(2,0,b"x",1473)
        for i in range(4): assert run(2,0,bytes([i]),1)
        assert not run(2,0,b"x",1)
        server.sendto(b"ticket",addr)
        assert run(1) and receive()==b"ticket"
        assert not run(3,mm) and run(3,rival)
        assert not run(2,0,b"x",1)
        for i in range(4): assert run(1)
        for i in range(4): assert server.recvfrom(10)==(bytes([i]),addr)
        assert run(2,0,b"peer",4) and run(1)
        assert peer.recvfrom(10)==(b"peer",addr)
        for sender,data in [(server,b"late"),(stranger,b"wrong"),(peer,b"x"*1473)]:
            sender.sendto(data,addr)
            assert run(1) and not receive()
        for i in range(20):
            data=bytes([i])*1472
            peer.sendto(data,addr)
            assert run(1) and receive()==data
        run(5)
        assert not run(1) and local.fileno()==-1
        print("PASS UDP loopback, queue bounds, handoff, sender filter, MTU, wrap, close")
