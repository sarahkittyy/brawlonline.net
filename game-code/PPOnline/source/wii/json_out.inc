// JsonOut and Line (json.h), included by json.cpp in the code blocks and by replay.cpp in the plugin, which reads no JSON.
JsonOut& JsonOut::text(const char* s) {
    sep();
    put('"');
    for(;*s;++s) {
        const unsigned char c=*s;
        if(c<32) { raw("\\u00"); put("0123456789abcdef"[c>>4]); put("0123456789abcdef"[c&15]); }
        else { if(c=='"' || c=='\\') put('\\'); put(char(c)); }
    }
    put('"');
    return *this;
}
JsonOut& JsonOut::num(long long v) {
    sep();
    char d[20]; unsigned i=0;
    unsigned long long u=v<0?0ull-(unsigned long long)v:(unsigned long long)v;
    if(v<0) put('-');
    if(u>>32) {   // no 64-bit division helper in the game's runtime
        unsigned hi=unsigned(u>>32),lo=unsigned(u);
        do {
            unsigned r=hi%10; hi/=10;
            unsigned a=(r<<16)|(lo>>16); r=a%10; a/=10;
            unsigned b=(r<<16)|(lo&0xffff); r=b%10; b/=10;
            lo=(a<<16)|b;
            d[i++]=char('0'+r);
        } while(hi|lo);
    } else { unsigned x=unsigned(u); do { d[i++]=char('0'+x%10); x/=10; } while(x); }
    while(i) put(d[--i]);
    return *this;
}
unsigned length(const char* s) { unsigned n=0; while(s && s[n]) ++n; return n; }
Line& Line::add(const char* t) {
    while(*t) {
        unsigned k=1;
        while((t[k]&0xc0)==0x80) ++k;
        if(n+k>=cap) break;
        while(k--) s[n++]=*t++;
    }
    s[n]=0;
    return *this;
}
Line& Line::num(long long v) {
    char d[24];
    JsonOut o(d,sizeof d);
    o.num(v); o.ok();
    return add(d);
}
