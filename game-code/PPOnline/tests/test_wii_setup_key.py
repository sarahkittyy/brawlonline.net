"""The setup key: unchanged for a free-for-all, and the PC's order (SetupKey) for team battles and stock control."""
import ctypes as c,random,sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).parent/"host")); from build import dll
L=dll("key",'#include "wii/setup_key.h"\nEXPORT unsigned key(const unsigned char* k,const unsigned char* mm,int stock,unsigned char* out) { unsigned char a[133]; for(int i=0;i<133;++i) a[i]=k[i]; return wii::SetupKey::write(a,mm,stock!=0,out); }',[])
rng=random.Random(7); out=(c.c_ubyte*145)()
for n in range(4000):
    key=bytes(rng.randrange(256) for _ in range(133)); mm=bytearray(rng.randrange(256) for _ in range(0x320)); teams,stock=n>>1&1,n&1; mm[0x13]=teams
    want=key[:32]+b"".join(key[32+4*i:36+4*i]+(bytes([mm[0x98+0x5c*i+0x0b]]) if teams else b"") for i in range(4))+key[48:116]+(b"".join(bytes(mm[0x98+0x5c*i+0x26:0x98+0x5c*i+0x28]) for i in range(4)) if stock else b"")+key[116:]
    size=L.key(key,bytes(mm),stock,out); assert bytes(out[:size])==want,(teams,stock)
    if not teams and not stock: assert want==key and size==133
print("PASS 4000 setup keys: free-for-all unchanged, teams and stock control in the PC's order")
