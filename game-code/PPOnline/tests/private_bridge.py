"""Private controlled match only, with disposable test credentials."""
from contextlib import contextmanager, ExitStack
import ipaddress
import socket
import threading
import select

TEST_PC="127.0.0.2"
LOCAL="127.0.0.1"

def tag(pc):
    address=ipaddress.IPv4Address(pc)
    if pc!=TEST_PC and not any(address in ipaddress.ip_network(net) for net in
                               ("10.0.0.0/8","172.16.0.0/12","192.168.0.0/16")):
        raise ValueError("Private test address required")
    if address.packed[-1] in (0,255):
        raise ValueError("Expected host address")
    return b"BWL\x01"+address.packed

@contextmanager
def bridge(enabled,pc=TEST_PC,wii=LOCAL):
    if not enabled:
        yield
        return
    tag(pc)
    if (pc,wii)!=(TEST_PC,LOCAL):
        tag(wii)
        if pc==wii or TEST_PC in (pc,wii):
            raise ValueError("Expected distinct private hosts")
    stop=threading.Event()
    counts=[0]*4
    with ExitStack() as stack:
        def bind(ip,port):
            sock=stack.enter_context(socket.socket(socket.AF_INET,socket.SOCK_DGRAM))
            sock.bind((ip,port))
            return sock
        back=bind(LOCAL,43321)
        ports=(43314,43332)
        front=[bind(pc,p) for p in ports]
        client=(wii,43323)
        # One fixed console and two fixed local services. Never learn or
        # forward destinations from packet contents or an unsolicited peer.
        def worker():
            while not stop.is_set():
                for s in select.select([back,*front],[],[],.01)[0]:
                    try:
                        data,src=s.recvfrom(65535)
                        if not 0<len(data)<=1472:
                            continue
                        if s is back:
                            if src[0]!=LOCAL or src[1] not in ports:
                                continue
                            i=ports.index(src[1])
                            front[i].sendto(data,client)
                            counts[2+i]+=1
                        elif src==client:
                            i=front.index(s)
                            back.sendto(data,(LOCAL,ports[i]))
                            counts[i]+=1
                    except ConnectionResetError:
                        continue
        thread=threading.Thread(target=worker)
        thread.start()
        try:
            yield counts
        finally:
            stop.set()
            thread.join()
            print("Private bridge packets",counts,flush=True)
        if not all(counts):
            raise RuntimeError("Missing traffic on one or more private bridge paths")
