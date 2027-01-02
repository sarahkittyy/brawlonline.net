#pragma once
// JSON from mm, the accounts service and the other players: hostile text. `parseJson` checks the
// whole text once (syntax, depth, no raw control characters); every later read is bounded by it.
// No tree, no allocation: a Json is a place in the text.
namespace wii {
struct Json {
    const char *p=nullptr,*end=nullptr;       // null: absent
    explicit operator bool() const { return p!=nullptr; }
    bool object() const { return p && *p=='{'; }
    bool array() const { return p && *p=='['; }
    bool string() const { return p && *p=='"'; }
    bool null() const { return p && *p=='n'; }
    Json at(const char* key) const;           // an object's member, the last of equal names
    Json first() const;                       // an array's entries: for(Json e=a.first(); e; e=a.next(e))
    Json next(Json entry) const;
    unsigned size() const;                    // an array's entries
    bool flag(bool fallback=false) const;     // true / false, else the fallback
    bool isFlag() const { return p && (*p=='t' || *p=='f'); }
    // A whole number in [lo, hi]; anything else leaves `out` alone.
    bool number(long long lo,long long hi,long long& out) const;
    int integer(int lo,int hi,int fallback) const { long long v; return number(lo,hi,v) ? int(v) : fallback; }
    bool decimal(double& out) const;          // finite
    // Clean UTF-8 (no control or bidi characters, whole characters only), NUL-terminated. Returns
    // its length; `out` is empty for anything but a string.
    unsigned text(char* out,unsigned cap,bool lines=false) const;   // lines: keeps its line breaks
    bool is(const char* ascii) const;         // a string without escapes
};
bool parseJson(const char* text,unsigned n,Json& root,unsigned depth=16);

// A bounded writer. `ok()` is false once anything did not fit or was no valid text.
struct JsonOut {
    char* out; unsigned cap,n; bool bad,comma;
    JsonOut(char* buffer,unsigned size) : out(buffer),cap(size),n(0),bad(false),comma(false) {}
    void put(char c) { if(n+1<cap) out[n++]=c; else bad=true; }
    void raw(const char* s) { while(*s) put(*s++); }
    void sep() { if(comma) put(','); comma=true; }
    JsonOut& key(const char* k) { sep(); put('"'); raw(k); put('"'); put(':'); comma=false; return *this; }
    JsonOut& open(char c) { sep(); put(c); comma=false; return *this; }        // { or [
    JsonOut& close(char c) { put(c); comma=true; return *this; }
    JsonOut& text(const char* utf8);
    JsonOut& num(long long v);
    __attribute__((noinline)) JsonOut& num(const char* k,unsigned v) { return key(k).num(v); }   // one small call for both
    JsonOut& flag(bool b) { sep(); raw(b?"true":"false"); return *this; }
    JsonOut& null() { sep(); raw("null"); return *this; }
    bool ok() { if(bad || !cap) { if(cap) out[0]=0; n=0; return false; } out[n]=0; return true; }
};

// A short line of text built in place (always NUL-terminated, cut at a whole character).
struct Line {
    char* s; unsigned cap,n;
    Line(char* buffer,unsigned size) : s(buffer),cap(size),n(0) { s[0]=0; }
    Line& add(const char* t);
    Line& num(long long v);
};
bool same(const char* a,const char* b);
unsigned length(const char* s);
void copyText(char* dst,unsigned cap,const char* src);
// UTF-8 as the game's UTF-16 units (a character past the BMP is '?'), zero-filled. lines: a line break stays one (online_menu.cpp, STATUS_BREAK).
void toUnits(unsigned short* dst,unsigned units,const char* utf8,bool lines=false);
}
