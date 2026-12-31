#pragma once
// The public half of the key that signs the Wii's app and game plugin (P-256, uncompressed point). The private half
// is not in the repository: tools/wii/release.py.
#ifndef BENCH   // tools/wii/bench.py has a key of its own (bench_server.h)
static const unsigned char ReleasePublic[65]={
    4,159,121,54,181,107,126,60,95,25,164,138,204,42,69,107,209,37,199,44,204,171,110,31,1,19,242,100,85
    ,15,137,132,129,76,168,228,234,235,214,205,108,65,250,119,39,223,145,86,1,188,143,193,92,32,90,50,42
    ,96,1,212,20,158,1,241,231
};
#else
#include "bench_server.h"
#endif
