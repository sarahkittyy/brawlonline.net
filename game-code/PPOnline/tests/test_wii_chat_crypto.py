"""Chat's cryptography (source/wii/chat_crypto.cpp): Sarah's published vectors, then random input against her own ChatCrypto.cpp and
Monocypher in both directions, with address and undefined-behaviour checks. Needs WSL's g++. Upstream is read with `git show`."""
import ctypes as c,os,re,subprocess,sys,tempfile
from pathlib import Path
here=Path(__file__).resolve().parent; root=here.parent; sys.path.insert(0,str(here/"host")); from build import dll
REPO=os.environ.get("BO_UPSTREAM","C:/BrawlLab/native"); REF="origin/main:"
show=lambda p: subprocess.run(["git","-C",REPO,"show",REF+p],check=True,capture_output=True).stdout
L=dll("chatcrypto",r'''
#include "wii/chat_crypto.h"
using namespace wii::chatcrypto;
EXPORT void vectors(byte* o) {     // the fixed inputs of docs/chat-protocol.md section 4
    static const char g[]="room-KFQB-12",from[]="11111111-1111-4111-8111-111111111111",to[]="22222222-2222-4222-8222-222222222222",text[]="hello \xef\xbd\x97\xef\xbd\x8f\xef\xbd\x92\xef\xbd\x8c\xef\xbd\x84 \xe3\x81\xad\xe3\x81\x93";
    byte a[32],b[32],ka[32],kb[32],nonce[24]; for(int i=0;i<32;++i) { a[i]=i; b[i]=0x20+i; ka[i]=0x40+i; kb[i]=0x60+i; } for(int i=0;i<24;++i) nonce[i]=0x80+i;
    identityPublic(o,a); identityPublic(o+32,b); groupPublic(o+64,ka); groupPublic(o+96,kb); signGroupKey(o+128,a,o,g,o+64); pairKey(o+192,ka,o+64,o+96,g);
    signMessage(o+224,a,o,g,from,1,text,28); seal(o+288,o+192,nonce,g,from,to,1,o+224,text,28);
}
''',["source/wii/chat_crypto.cpp"])
doc=show("docs/chat-protocol.md").decode(); want=b"".join(bytes.fromhex(re.search(r"\| "+n+r" \| `([0-9a-f]+)`",doc)[1]) for n in
    ("Sender identity key","Recipient identity key","Sender kx","Recipient kx","Sender kxSig","Pair key","Message sig","Box"))
got=c.create_string_buffer(len(want)); L.vectors(got); assert got.raw==want; print(f"published vectors: {len(want)} bytes equal")
w=lambda p: re.sub(r"^([A-Za-z]):",lambda m:"/mnt/"+m[1].lower(),str(p).replace("\\","/"))
with tempfile.TemporaryDirectory() as tmp:
    d=Path(tmp); (d/"BrawlOnline/Online").mkdir(parents=True); (d/"Common").mkdir()
    for f in ("monocypher.c","monocypher.h","monocypher-ed25519.c","monocypher-ed25519.h"): (d/f).write_bytes(show("dolphin/Externals/monocypher/"+f))
    (d/"ChatCrypto.cpp").write_bytes(show("core/src/Online/ChatCrypto.cpp")); (d/"BrawlOnline/Online/ChatCrypto.h").write_bytes(show("core/include/BrawlOnline/Online/ChatCrypto.h"))
    (d/"Common/Random.h").write_text("#pragma once\n#include <cstddef>\nnamespace Common::Random { void Generate(void*,size_t); }\n"); (d/"Common/CommonTypes.h").write_text("#pragma once\n#include <cstdint>\n#include <cstddef>\nusing u8=uint8_t; using u16=uint16_t; using u32=uint32_t; using u64=uint64_t; using s32=int32_t;\n")
    F="-O1 -g -w -fsanitize=address,undefined -fno-sanitize-recover=all"; D=w(d)
    n=int(sys.argv[1]) if len(sys.argv)>1 else 500
    # A file, not `bash -c`: wsl.exe hands the words to a shell of its own, which would expand the $ first.
    (d/"run.sh").write_text(f"""cd {D}
ok() {{ for p in "$@"; do wait $p || exit 1; done; }}
gcc {F} -c monocypher.c & a=$!
gcc {F} -c monocypher-ed25519.c & b=$!
g++ -std=c++20 {F} -I. -c ChatCrypto.cpp & c=$!
g++ -std=c++20 {F} -I{w(root)}/include -c {w(root)}/source/wii/chat_crypto.cpp -o wii.o & e=$!
g++ -std=c++20 {F} -I. -I{w(root)}/include -c {w(here)}/host/chat_crypto_diff.cpp -o t.o & f=$!
ok $a $b $c $e $f
g++ {F} *.o -o t || exit 1
p=""; for s in 1 2 3 4; do ./t {n} $s & p="$p $!"; done; ok $p
""",newline="\n")
    r=subprocess.run(["wsl","--","bash",D+"/run.sh"],capture_output=True,text=True,encoding="utf8",errors="replace")
    done=re.findall(r"chat crypto: (\d+) rounds against the PC's ChatCrypto.cpp, (\d+) checks passed",r.stdout)
    assert r.returncode==0 and len(done)==4 and all(int(a)==n for a,_ in done),(r.returncode,r.stdout[-600:],r.stderr[-1500:])
    print(f"against the PC's ChatCrypto.cpp, both directions: {4*n} random rounds, {sum(int(b) for _,b in done)} checks, ASan and UBSan clean")
