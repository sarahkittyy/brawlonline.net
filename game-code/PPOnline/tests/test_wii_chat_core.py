"""Chat's protocol (source/wii/chat_core.cpp) against the PC client's own Chat.cpp, ChatText.cpp and ChatCrypto.cpp (read with `git show`):
the same player on both, one against the other, and junk. Address and undefined-behaviour checks. Needs WSL's g++.
test_wii_chat_core.py [SCALE [SEED]]: scale 1 is the ordinary length, SEED moves all eight seeds."""
import os,re,subprocess,sys,tempfile
from pathlib import Path
here=Path(__file__).resolve().parent; root=here.parent; REPO=os.environ.get("BO_UPSTREAM","C:/BrawlLab/native"); scale=float(sys.argv[1]) if len(sys.argv)>1 else 1; seed=int(sys.argv[2]) if len(sys.argv)>2 else 0
show=lambda p: subprocess.run(["git","-C",REPO,"show","origin/main:"+p],check=True,capture_output=True).stdout
w=lambda p: re.sub(r"^([A-Za-z]):",lambda m:"/mnt/"+m[1].lower(),str(p).replace("\\","/"))
SHIMS={
"Common/CommonTypes.h":"#include <cstdint>\n#include <cstddef>\nusing u8=uint8_t; using u16=uint16_t; using u32=uint32_t; using u64=uint64_t; using s32=int32_t;\n",
"Common/Random.h":"#include <cstddef>\nnamespace Common::Random { void Generate(void*,size_t); }\n",
"Common/Timer.h":"#include \"Common/CommonTypes.h\"\nextern long long fake_ms;\nnamespace Common { struct Timer { static u64 NowMs() { return (u64)fake_ms; } }; }\n",
"Common/Config/Config.h":"namespace Config { template<class A,class B> void SetBaseOrCurrent(const A&,const B&) {} }\n",
"BrawlOnline/Config/OnlineSettings.h":"namespace Config { inline int ONLINE_DISABLE_CHAT; }\n",
"Common/Logging/Log.h":"#define NOTICE_LOG_FMT(...) (void)0\n#define WARN_LOG_FMT(...) (void)0\n#define INFO_LOG_FMT(...) (void)0\n",
"Common/StringUtil.h":"#include <filesystem>\n#include <string>\ninline std::filesystem::path StringToPath(const std::string& s) { return s; }\n",
"Common/FileUtil.h":"""#include <map>
#include <string>
#include "Common/CommonTypes.h"
extern std::map<std::string,std::string> test_files; enum { D_ONLINE_IDX };
namespace File { enum class IfAbsentBehavior { NoConsoleWarning }; inline std::string GetUserPath(int) { return "/on/"; } inline bool Exists(const std::string& p) { return test_files.count(p); }
inline u64 GetSize(const std::string& p) { return test_files.count(p)?test_files[p].size():0; } inline bool ReadFileToString(const std::string& p,std::string& o) { if(!test_files.count(p)) return false; o=test_files[p]; return true; }
inline bool CreateFullPath(const std::string&) { return true; } inline bool WriteStringToFile(const std::string& p,std::string_view s) { test_files[p]=std::string(s); return true; }
inline bool Rename(const std::string& a,const std::string& b) { if(!test_files.count(a)) return false; test_files[b]=test_files[a]; test_files.erase(a); return true; } inline bool Delete(const std::string& p,IfAbsentBehavior) { return test_files.erase(p)!=0; } }
""",
"fmt/format.h":"#include <format>\nnamespace fmt { template<class... A> std::string format(std::string_view f,const A&... a) { return std::vformat(f,std::make_format_args(a...)); } }\n",
"BrawlOnline/Online/User.h":"#include <string>\n",
"BrawlOnline/Online/OnlineClient.h":"""#include <string>
extern std::string test_uid; extern bool test_connected;
namespace Online { namespace Matchmaking { enum class State { Idle,ConnectionSuccess }; } namespace Client { struct Info { std::string uid; }; struct User { Info GetUserInfo() const { return {test_uid}; } }; inline User GetUser() { return {}; } struct Match { Matchmaking::State state; }; inline Match GetMatchState() { return {test_connected?Matchmaking::State::ConnectionSuccess:Matchmaking::State::Idle}; } } }
""",
"BrawlOnline/Online/SpectatorChat.h":"""#include "BrawlOnline/Online/Chat.h"
namespace Online::SpectatorChat { inline bool Active() { return false; } inline std::optional<Chat::View> GetView(u64) { return {}; } inline Chat::SendResult Send(const std::string&) { return Chat::SendResult::NoGroup; } inline void SetHidden(const std::string&,bool) {} inline bool IsHidden(const std::string&) { return false; } inline bool Report(const std::string&) { return false; } inline picojson::object Status() { return {}; } }
""",
"BrawlOnline/Rollback/PeerData.h":"#include <string_view>\nnamespace Gprb::PeerData { inline bool JsonSafeToParse(std::string_view) { return true; } }\n",   # both parsers see only what both accept
"test_world.h":"#include <algorithm>\n#include <cstdio>\n#include <cstdlib>\n#include <deque>\n#include <memory>\n#include <sstream>\n#include \"BrawlOnline/Online/Chat.h\"\n#include \"BrawlOnline/Online/ChatCrypto.h\"\n#include \"BrawlOnline/Online/ChatText.h\"\n",
}
KEEP=os.environ.get("CHAT_KEEP")   # a folder to build in and leave behind, for debugging
with tempfile.TemporaryDirectory(dir=KEEP,delete=not KEEP) as tmp:
    d=Path(tmp)
    if KEEP: print(d)
    for p,t in SHIMS.items(): (d/p).parent.mkdir(parents=True,exist_ok=True); (d/p).write_text("#pragma once\n"+t,newline="\n")
    for f in ("monocypher.c","monocypher.h","monocypher-ed25519.c","monocypher-ed25519.h"): (d/f).write_bytes(show("dolphin/Externals/monocypher/"+f))
    (d/"picojson.h").write_bytes(show("dolphin/Externals/picojson/picojson.h"))
    for n in ("Chat","ChatCrypto","ChatText"): (d/f"BrawlOnline/Online/{n}.h").write_bytes(show(f"core/include/BrawlOnline/Online/{n}.h")); (d/f"{n}.cpp").write_bytes(show(f"core/src/Online/{n}.cpp"))
    t=(d/"Chat.cpp").read_text(encoding="utf8"); a="using Clock = std::chrono::steady_clock;"; assert t.count(a)==1   # the only change to her file: the clock
    t=t.replace(a,"struct Clock { using duration=std::chrono::nanoseconds; using rep=duration::rep; using period=duration::period; using time_point=std::chrono::time_point<Clock>; static constexpr bool is_steady=true; static time_point now() { return time_point(std::chrono::milliseconds(fake_ms)); } };")
    (d/"Chat.cpp").write_text(t,encoding="utf8",newline="\n")
    F="-O1 -g -w -fsanitize=address,undefined -fno-sanitize-recover=all"; I=f"-I. -I{w(root)}/include"; src=w(root)+"/source/wii"; n=lambda k: max(1,int(k*scale))
    jobs=[f"twin {n(700)} {s+seed}" for s in (1,2,3)]+[f"pair {n(40)} {s+seed}" for s in (1,2)]+[f"junk {n(6000)} {s+seed}" for s in (1,2,3)]
    cc="".join(f"g++ -std=c++20 {F} {I} -c {f} -o {o}.o & p=\"$p $!\"\n" for f,o in [(x+".cpp",x) for x in ("Chat","ChatCrypto","ChatText")]+[(f"{src}/{x}.cpp","w_"+x) for x in ("chat_core","chat_jobs","chat_text","chat_crypto","json")]+[(w(here)+"/host/chat_pc_diff.cpp","t")])
    (d/"run.sh").write_text(f"cd {w(d)}\np=\"\"\nok() {{ for q in $p; do wait $q || exit 1; done; p=\"\"; }}\ngcc {F} -c monocypher.c & p=\"$p $!\"\ngcc {F} -c monocypher-ed25519.c & p=\"$p $!\"\n{cc}ok\ng++ {F} *.o -o t || exit 1\n"+"".join(f"./t {j} & p=\"$p $!\"\n" for j in jobs)+"ok\n",newline="\n")
    r=subprocess.run(["wsl","--","bash",w(d)+"/run.sh"],capture_output=True,text=True,encoding="utf8",errors="replace")
    done=[l for l in r.stdout.splitlines() if re.match(r"(twin|pair|junk) \d+: ",l)]
    if r.returncode or len(done)!=len(jobs): print("\n".join(l[:2600] for l in r.stdout.splitlines() if "FAIL" in l or l.startswith("  "))[:6000],"\n".join(l[:300] for l in r.stderr.splitlines() if re.search("error|ERROR|#[0-4] ",l))[:3000]); sys.exit(f"FAILED: {len(done)} of {len(jobs)} runs finished")
    print("\n".join(done))
