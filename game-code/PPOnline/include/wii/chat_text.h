#pragma once
// The cleaner every chat line goes through, typed or received (docs/chat-protocol.md section 5): the PC client's
// ChatText.cpp, with bounded buffers.
namespace wii { namespace chattext {
enum : unsigned { MaxPoints=100,MaxBytes=300,NamePoints=32 };
// One character of strict UTF-8 at `pos`, which moves past it; false for anything that is none.
bool decode(const char* s,unsigned n,unsigned& pos,unsigned& cp);
// Returns the cleaned length (NUL-terminated in `out`), or 0: invalid UTF-8 or nothing left. `out` may not be `s`.
unsigned clean(char* out,unsigned cap,const char* s,unsigned n,unsigned points=MaxPoints,unsigned bytes=MaxBytes);
unsigned truncate(const char* s,unsigned n,unsigned points,unsigned bytes);   // the length that fits, whole characters
unsigned points(const char* s,unsigned n);
unsigned wordRubout(const char* s,unsigned n,unsigned cursor);               // where Ctrl+W deletes back to
} }
