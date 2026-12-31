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
    unsigned time;
    unsigned clock(){return time;}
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
    case 7: { const Packet* q=transport.receive(); if(!q) return -1; const int ms=Transport::pong(*q)?int(Transport::took(*q,n)):-2; transport.release(); return ms; }
    case 6: transport.bundle({0,0},n!=0); return transport.bundled({0,0}) && transport.bundled(addr);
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
                  ("read",c.CFUNCTYPE(I,c.POINTER(Address),P,I)),("close",c.CFUNCTYPE(None)),("time",c.c_uint)]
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
        # Several of GekkoNet's messages for a player who takes them so: one datagram, as the PCs make it.
        def bundle(*messages): return b"B"+b"".join(len(m).to_bytes(2,"little")+m for m in messages)
        ack,sum_,pads=b"\x03ack",b"\x06checksum",b"\x01"+bytes(range(256))*2
        def put(*packets):
            for p in packets: assert run(2,0,p,len(p))
            assert run(1)
        put(b"G"+ack,b"G"+pads)
        assert peer.recvfrom(1472)[0]==b"G"+ack and peer.recvfrom(1472)[0]==b"G"+pads   # its state said nothing yet
        assert run(6,rival,None,1)==1
        put(b"G"+ack,b"G"+sum_,b"G"+pads,b"C{}")
        assert peer.recvfrom(1472)[0]==bundle(ack,sum_,pads) and peer.recvfrom(1472)[0]==b"C{}"
        put(b"C{}",b"G"+pads,b"G"+pads,b"G"+pads)               # no larger than the PCs take
        assert [peer.recvfrom(1472)[0] for _ in range(3)]==[b"C{}",bundle(pads,pads),b"G"+pads]
        put(b"G"+ack)
        assert peer.recvfrom(1472)[0]==b"G"+ack
        # And read: each message as the packet it would have been, whatever is around it.
        peer.sendto(bundle(pads,ack,sum_),addr); peer.sendto(b"C{}",addr); peer.sendto(bundle(ack),addr)
        assert run(1)
        assert [receive() for _ in range(6)]==[b"G"+pads,b"G"+ack,b"G"+sum_,b"C{}",b"G"+ack,b""]
        # A bundle whose lengths do not add up is nothing at all.
        for bad in [b"B",b"B\0",b"B\0\0",bundle(ack)[:-1],bundle(ack)+b"\1",bundle(ack)+b"\0\0",b"B\xff\xffxx",bundle(*[b"x"]*65)]:
            peer.sendto(bad,addr); peer.sendto(b"after",addr)
            assert run(1) and receive()==b"after" and not receive(),bad
        peer.sendto(bundle(*[b"x"]*64),addr)
        assert run(1) and [receive() for _ in range(65)]==[b"Gx"]*64+[b""]
        # Pings are the worker's: answered as they came though the game takes nothing (it loads a match), also once there is
        # no room for more. What the other side repeats by itself goes then, its inputs don't.
        def ping(k):
            data=b"P"+bytes([k])*8
            peer.sendto(data,addr)
            assert run(1)
            return peer.recvfrom(1472)[0]==b"Q"+data[1:]
        assert ping(1) and receive()==b""
        for i in range(4): peer.sendto(b"C"+bytes([i]),addr)
        assert run(1) and ping(2)
        for i in range(6): peer.sendto(b"C"+b"x"*400,addr)
        for i in range(4): assert run(1)
        for i in range(3): peer.sendto(b"F"+b"x"*400,addr)
        assert run(1) and ping(3)
        inputs=[b"Cleave",*(b"G"+bytes([i])*20 for i in range(3))]
        for data in inputs: peer.sendto(data,addr)
        for _ in range(3): assert run(1)
        got=[]
        for _ in range(12):
            got.append(receive()); run(1)
        assert got[:4]==[b"C"+bytes([i]) for i in range(4)] and [g for g in got if g in inputs]==inputs,got
        assert ping(4) and receive()==b""
        # Ours: timed from the line and back to it, however late the game asks, over the clock's wrap too.
        ms=60750
        for sent in [5,2**32-20*ms]:
            host.time=sent
            assert run(2,0,b"P"+b"abcd"+bytes(4),9) and run(1)
            data=peer.recvfrom(1472)[0]
            assert data[:5]==b"Pabcd" and len(data)==9
            host.time=(sent+70*ms+99)%2**32
            peer.sendto(b"Q"+data[1:],addr)
            assert run(1)
            host.time=(sent+900*ms)%2**32
            run(1)
            assert receive()==b"Qabcd"+bytes(4)+(70).to_bytes(4,"little")
        peer.sendto(b"Q"+data[1:],addr); peer.sendto(b"Q"+bytes(12),addr)   # the second is no pong of ours
        host.time=(sent+80*ms)%2**32
        assert run(1) and run(7,0,None,500)==80 and run(7)==-1
        run(5)
        assert not run(1) and local.fileno()==-1
        print("PASS UDP loopback, queue bounds, handoff, bundles, sender filter, MTU, wrap, pings, close")
