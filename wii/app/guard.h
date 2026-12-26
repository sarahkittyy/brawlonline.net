#include <fcntl.h>
#pragma once
// Older cards had a changed Project+ launcher here: put the original back.
namespace guard {
static constexpr char app[]="sd:/apps/project+/boot.dol";
static constexpr char backup[]="sd:/apps/brawl-wii-check/stock321.dol";
static bool absent(const char* path) {
    struct stat st;
    return stat(path,&st)!=0 && errno==ENOENT;
}
static bool recover() {
    if(!absent(app) || !matches(backup,original)) return false;
    return !rename(backup,app) && matches(app,original);
}
}
