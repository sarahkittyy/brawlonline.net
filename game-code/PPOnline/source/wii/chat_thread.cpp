// Chat's worker thread, its memory and its identity key, on the console.
#ifdef WII_CHAT_MODULE
#include "wii/chat_api.h"
#include <revolution/types.h>
#include <OS/OSThread.h>
#include <gf/gf_file_io_handle.h>
#include <memory.h>
namespace wii { namespace chat {
namespace {
// Below the game (16), the network threads (18, 19, 24) and above the idle thread: a key exchange of 8 ms only
// ever runs in time nobody else wants, so it cannot hold up a frame.
enum : unsigned { Priority=28,StackBytes=6*1024,Tick=60750 };   // the deepest call takes 2.4 KB
enum : unsigned { Idle,Ready,Done };
alignas(32) OSThread thread;
Job job;
chatcrypto::Random pool;
StoredKey key;
unsigned state,stirred[2];
bool running,fromFile;
byte* block;                                  // MemoryBytes of buffers, then the stack
static_assert(Api::Extra==MemoryBytes+StackBytes && !(Api::Extra&31),"what the plugin allocates with the block");
unsigned timeBase() { unsigned t; asm volatile("mftb %0":"=r"(t)); return t; }
void* worker(void*) {
    while(true) {
        if(__atomic_load_n(&state,__ATOMIC_ACQUIRE)==Ready) {
            const unsigned noise[4]={timeBase(),__atomic_load_n(&stirred[0],__ATOMIC_RELAXED),__atomic_load_n(&stirred[1],__ATOMIC_RELAXED),job.epoch};
            pool.add(noise,sizeof noise);
            // No account yet, so no secret in the pool: a hundred wake-ups, each at a time that the interrupts, the
            // caches and the game's own load decide to a few 16 ns.
            if(job.kind==Kind::SignKey) for(unsigned i=0;i<100;++i) {
                OSSleepTicks(Tick/2);
                const unsigned t[2]={timeBase(),__atomic_load_n(&stirred[i&1],__ATOMIC_RELAXED)};
                pool.add(t,sizeof t);
            }
            run(job,pool);
            __atomic_store_n(&state,unsigned(Done),__ATOMIC_RELEASE);
        }
        OSSleepTicks(Tick*8);
    }
    return nullptr;
}
bool readKey() {
    gfFileIOHandle file;
    file.read("plugins/bo-chat.bin",Heaps::MenuInstance,0);
    void* p=file.getBuffer();
    bool ok=p && file.getSize()==sizeof key;
    if(ok) { memcpy(&key,p,sizeof key); chatcrypto::wipe(p,sizeof key); ok=key.valid(); }
    if(p) free(p);
    file.release();
    return ok;
}
}
Job* idleJob() { return __atomic_load_n(&state,__ATOMIC_ACQUIRE)==Idle ? &job : nullptr; }
void submitJob() { __atomic_store_n(&state,unsigned(Ready),__ATOMIC_RELEASE); }
bool jobDone() {
    if(__atomic_load_n(&state,__ATOMIC_ACQUIRE)!=Done) return false;
    __atomic_store_n(&state,unsigned(Idle),__ATOMIC_RELEASE);
    return true;
}
void stir(unsigned a,unsigned b) {
    __atomic_store_n(&stirred[0],(stirred[0]<<7|stirred[0]>>25)^a^timeBase(),__ATOMIC_RELAXED);
    __atomic_store_n(&stirred[1],(stirred[1]<<11|stirred[1]>>21)^b,__ATOMIC_RELAXED);
}
bool kept() { return fromFile; }
void workspace(byte* buffers) { block=buffers; memory(buffers); }
bool wake() {
    if(running) return true;
    if(!block || !OSCreateThread(&thread,worker,nullptr,block+MemoryBytes+StackBytes,StackBytes,Priority,0)) return false;
    // The console's clock and what the game's start left in memory, before the worker has the pool.
    const unsigned t=timeBase();
    pool.add(&t,4); pool.add((const void*)0x80000000,0x3400); pool.add((const void*)0x805a0000,0x1000);
    running=true;
    OSResumeThread(&thread);
    return true;
}
void start(const char* uid,const char* secret) {
    static bool seeded;
    if(!uid || !secret || !block || (running && !idleJob())) return;
    if(!seeded) {
        // The seed is secret and from a good source, the time is new at every start: what BLAKE2b makes of them
        // nobody can tell without the file.
        fromFile=readKey();
        const unsigned t=timeBase();
        pool.add(&t,4); pool.add(secret,length(secret)); pool.add(uid,length(uid)); pool.add((const void*)0x80000000,0x40);
        if(fromFile) { pool.add(key.seed,32); pool.add(key.fresh,32); }
        else pool.take(key.seed,32);
        seeded=true;
        if(!wake()) return;
    }
    begin(uid,key.seed);
}
} }
#endif
