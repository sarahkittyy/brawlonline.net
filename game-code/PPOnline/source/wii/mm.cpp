#include "wii/build_info.h"
#include "wii/mm.h"

namespace wii {
namespace {
struct Writer {
    char* out;
    unsigned remaining;
    void put(char c) {
        if (remaining) { *out++ = c; --remaining; }
    }
    void raw(const char* s) { while (*s && remaining) put(*s++); }
    void quote(const char* s) {
        if (!s) { remaining = 0; return; }
        put('"');
        while (*s && remaining) {
            unsigned char c = *s++;
            if (c < 32) {
                const char* hex = "0123456789abcdef";
                raw("\\u00"); put(hex[c >> 4]); put(hex[c & 15]);
            } else {
                if (c == '"' || c == '\\') put('\\');
                put(c);
            }
        }
        put('"');
    }
    void byte(unsigned n) {
        if (n >= 100) put('0' + n / 100);
        if (n >= 10) put('0' + n / 10 % 10);
        put('0' + n % 10);
    }
};
}
// core/src/Online/Matchmaking.cpp, EncodeConnectCode. Limit the Wii keypad
// to the ASCII letters, digits and separator supported by Direct.
unsigned lookupBytes(const char* code, unsigned char* out, unsigned capacity) {
    if (!code || !out) return 0;
    unsigned n = 0;
    bool separator = false;
    for (; *code; ++code) {
        if (n + 2 > capacity || n >= 32) return 0;
        unsigned char ch = *code, lead = 0x82, tail;
        if (ch >= '0' && ch <= '9') tail = 0x4f + ch - '0';
        else if (!separator && ch >= 'A' && ch <= 'Z') tail = 0x60 + ch - 'A';
        else if (!separator && ch >= 'a' && ch <= 'z') tail = 0x81 + ch - 'a';
        else if (ch == '#' && !separator && n && code[1]) {
            separator = true;
            lead = 0x81;
            tail = 0x94;
        } else return 0;
        out[n++] = lead;
        out[n++] = tail;
    }
    return separator ? n : 0;
}

unsigned roomBytes(const char* code, unsigned char* out, unsigned capacity) {
    unsigned n = 0;
    for (; code && *code; ++code) {
        if (*code < 'A' || *code > 'Z' || n + 2 > capacity) return 0;
        out[n++] = 0x82;
        out[n++] = (unsigned char)(0x60 + *code - 'A');
    }
    return n;
}

unsigned encode(char* out, unsigned capacity, const Identity& id, Request kind,
                const char* lan, const unsigned char* code, unsigned count, const SearchAgain* again) {
    const bool coded = kind == Direct || kind == RoomGame || kind == Twos;
    if (!out || !capacity) return 0;
    *out = 0;
    if (!id.uid || !*id.uid || !id.playKey || !*id.playKey ||
        !id.version || !*id.version || !id.game || !*id.game ||
        kind > Twos || (coded ? ((!code || !count) && kind != Twos) || count > 32 || count % 2 : count != 0))
        return 0;
    Writer w = {out, capacity};
    w.raw(R"({"type":)");
    w.quote(kind == Hello ? "hello" : "create-ticket");
    w.raw(R"(,"user":{"uid":)"); w.quote(id.uid);
    w.raw(R"(,"playKey":)"); w.quote(id.playKey);
    if (kind == Hello) {
        w.raw(R"(},"gameAlive":true)");
        if(id.chatKey) {
            for(unsigned i=0;i<64;++i) {
                const char c=id.chatKey[i];
                if(!((c>='0' && c<='9') || (c>='a' && c<='f'))) {
                    *out=0;
                    return 0;
                }
            }
            if(id.chatKey[64]) { *out=0; return 0; }
            w.raw(R"(,"chatKey":)");
            w.quote(id.chatKey);
        }
    } else {
        w.raw(R"(,"connectCode":)"); w.quote(id.connectCode);
        w.raw(R"(,"displayName":)"); w.quote(id.displayName);
        w.raw(R"(},"search":{"mode":)"); w.byte(kind == Direct ? 2 : kind == RoomGame ? 3 : kind == Ranked ? 0 : kind == Twos ? 5 : 1);
        w.raw(R"(,"connectCode":[)");
        for (unsigned i = 0; i < count; ++i) {
            if (i) w.put(',');
            w.byte(code[i]);
        }
        w.raw("]");
        if (again && again->requeue) w.raw(R"(,"requeue":true)");
        if (again && again->avoidCount) {
            w.raw(R"(,"avoid":[)");
            for (unsigned i = 0; i < again->avoidCount && i < 3; ++i) { if (i) w.put(','); w.quote(again->avoid[i]); }
            w.raw(R"(],"after":)"); w.quote(again->after);
        }
        w.raw(R"(},"ipAddressLan":)"); w.quote(lan);
    }
    w.raw(R"(,"platform":"wii","engine":"wii-native","netcode":)" WII_NETCODE_TEXT R"(,"appVersion":)");
    w.quote(id.version);
    w.raw(R"(,"engineVersion":)"); w.quote(id.engineVersion);
    w.raw(R"(,"game":)"); w.quote(id.game);
    w.put('}');
    if (!w.remaining) { *out = 0; return 0; }
    w.put(0);
    return capacity - w.remaining - 1;
}
}
