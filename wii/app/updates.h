#pragma once
// The update check at the start, behind the home screen: it only reads the feed. Whatever is newer is then downloaded
// and installed in front, with the usual screens (main.cpp, inspect).
namespace updates {
static lwp_t thread=LWP_THREAD_NULL;
static volatile bool over=false;
static bool ok=false;                            // the feed was read; direct::newest is from it
#ifdef BENCH
static void (*after)()=nullptr;                  // bench.h
#endif
static void* work(void*) {
    ok=direct::feed();
#ifdef BENCH
    if(ok && after) after();
#endif
    over=true;
    return nullptr;
}
static void begin() {
    over=ok=false;
    // Below the menu's own thread (64): it draws first.
    if(LWP_CreateThread(&thread,work,nullptr,nullptr,64*1024,40)<0) thread=LWP_THREAD_NULL;
}
static bool running() { return thread!=LWP_THREAD_NULL; }
static void join() {
    if(!running()) return;
    LWP_JoinThread(thread,nullptr);
    thread=LWP_THREAD_NULL;
}
// Nothing else may talk to the server while the check does: they share direct.h's buffers. True: it was cut short.
static bool cancel() {
    if(!running()) return false;
    online::abandon=true;
    join();
    online::abandon=false;
    return !ok;
}
}
