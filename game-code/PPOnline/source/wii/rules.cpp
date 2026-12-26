#include "wii/rules.h"
namespace wii {
namespace {
using Byte=unsigned char;
// Offsets in PPOM::Rules (ppom.h; MatchRules.h RU_*).
enum { Valid=0,Style=1,Stocks=2,Time=3,Damage=4,TeamAttack=5,Pause=6,Frequency=7,Switch=8,Hazards=16,
       LCancel=17,Assist=18,StockControl=19,HazardStages=24 };
const char Invalid[]="Invalid rules from the server.";
const char Unknown[]="Update to play with these rules.";
const char* const styles[]={"time","stock","coin"};
struct Row { const char *key,*a,*b; };
const Row rows[8]={{"stamina","300","stamina"},{"size","mega","mini"},{"attack","element","regen"},{"body","metal","clear"},
                   {"status","turbo","bunny"},{"gravity","light","heavy"},{"speed","wild","fast"},{"other","meter","all-star"}};
// A member's name without escapes against a list. 0xFF: none of them.
unsigned named(Json key,const char* const* list,unsigned n) {
    for(unsigned i=0;i<n;++i) if(key.is(list[i])) return i;
    return 255;
}
// Walks an object's members (Json keeps no names): the name's value at `q`, then the next.
struct Members {
    Json object,name,value;
    const char* q;
    Members(const Json& o) : object(o),q(o.p+1) {}
    static const char* blank(const char* p,const char* end) { while(p<end && (*p==' '||*p=='\n'||*p=='\r'||*p=='\t')) ++p; return p; }
    bool next() {
        // An object's inside reads as an array's of "name" : value pairs once each end is known.
        q=blank(q,object.end);
        if(q<object.end && *q==',') q=blank(q+1,object.end);
        if(q>=object.end || *q!='"') return false;
        const char* e=q+1;
        while(e<object.end && *e!='"') e+=*e=='\\'?2:1;
        name.p=q; name.end=e+1;
        q=blank(e+1,object.end);
        q=blank(q+1,object.end);
        // The value's end: an array made of the rest starts with it.
        unsigned depth=0; bool quoted=false;
        const char* v=q;
        for(;q<object.end;++q) {
            const char c=*q;
            if(quoted) { if(c=='\\') ++q; else if(c=='"') quoted=false; continue; }
            if(c=='"') quoted=true;
            else if(c=='{'||c=='[') ++depth;
            else if(c=='}'||c==']') { if(!depth) break; --depth; }
            else if(c==',' && !depth) break;
        }
        value.p=v; value.end=q;
        while(value.end>v && (value.end[-1]==' '||value.end[-1]=='\n'||value.end[-1]=='\r'||value.end[-1]=='\t')) --value.end;
        return true;
    }
};
bool byte(const Json& o,const char* key,int lo,int hi,Byte& out) {
    const Json v=o.at(key);
    long long n;
    if(!v) return true;
    if(!v.number(lo,hi,n)) return false;
    out=Byte(n);
    return true;
}
bool flag(const Json& o,const char* key,Byte& out) {
    const Json v=o.at(key);
    if(!v) return true;
    if(!v.isFlag()) return false;
    out=v.flag();
    return true;
}
}
bool MatchRules::equals(const MatchRules& b) const {
    const Byte *x=(const Byte*)this,*y=(const Byte*)&b;
    for(unsigned i=0;i<sizeof *this;++i) if(x[i]!=y[i]) return false;
    return true;
}
const char* readRules(const Json& owner,MatchRules& r) {
    const auto clear=[&] { Byte* p=(Byte*)&r; for(unsigned i=0;i<sizeof r;++i) p[i]=0; };
    const auto fail=[&](const char* text) { clear(); return text; };
    clear();
    const Json o=owner.at("rules");
    if(!o || o.null()) return nullptr;
    if(!o.object()) return fail(Invalid);
    static const char* const known[]={"style","stocks","timeMinutes","damageRatio","teamAttack","pause","itemFrequency",
        "itemSwitch","hazards","autoLCancel","inputAssist","stockControl","hazardStages","special","staminaType",
        "scoreDisplay","damageGauge","mkStageClause","icsFdClause","ledgeGrabLimit"};
    for(Members m(o);m.next();) if(named(m.name,known,sizeof known/sizeof *known)==255) return fail(Unknown);
    Byte* b=r.main;
    b[Valid]=1; b[Style]=1; b[Stocks]=4; b[Time]=8; b[Damage]=10; b[TeamAttack]=1; b[Pause]=1; b[Switch+1]=6;
    r.special[8]=1;
    Byte gauge=1;
    if(const Json s=o.at("style")) {
        const unsigned i=named(s,styles,3);
        if(i==255) return fail(Invalid);
        b[Style]=Byte(i);
    }
    if(!byte(o,"stocks",1,99,b[Stocks]) || !byte(o,"timeMinutes",b[Style]==2,99,b[Time]) || !byte(o,"itemFrequency",0,6,b[Frequency]) ||
       !byte(o,"staminaType",1,5,r.special[8]) || !flag(o,"teamAttack",b[TeamAttack]) || !flag(o,"hazards",b[Hazards]) ||
       !flag(o,"autoLCancel",b[LCancel]) || !flag(o,"inputAssist",b[Assist]) || !flag(o,"stockControl",b[StockControl]) ||
       !flag(o,"scoreDisplay",r.brawl[0]) || !flag(o,"damageGauge",gauge) || !flag(o,"mkStageClause",r.brawl[2]) ||
       !flag(o,"icsFdClause",r.icsFdClause) || !byte(o,"ledgeGrabLimit",0,255,r.ledgeGrabLimit)) return fail(Invalid);
    r.brawl[1]=!gauge;
    if(const Json p=o.at("pause")) {
        if(!p.is("normal") && !p.is("hold")) return fail(Invalid);
        b[Pause]=p.is("normal");
    }
    if(const Json d=o.at("damageRatio")) {
        double v;
        if(!d.decimal(v)) return fail(Invalid);
        v*=10;
        const int tenths=v>0 && v<100 ? int(v+0.5) : 0;
        const double off=v-tenths;
        if(off>1e-6 || off<-1e-6 || tenths<5 || tenths>20) return fail(Invalid);
        b[Damage]=Byte(tenths);
    }
    if(const Json s=o.at("itemSwitch")) {
        unsigned n=0;
        if(!s.array() || s.size()!=8) return fail(Invalid);
        for(Json e=s.first();e;e=s.next(e)) {
            long long v;
            if(!e.number(0,255,v)) return fail(Invalid);
            b[Switch+n++]=Byte(v);
        }
    }
    if(const Json s=o.at("hazardStages")) {
        unsigned n=0;
        if(!s.array() || s.size()>8) return fail(Invalid);
        for(Json e=s.first();e;e=s.next(e)) {
            long long v;
            if(!e.number(1,255,v)) return fail(Invalid);
            for(unsigned i=0;i<n;++i) if(b[HazardStages+i]==v) return fail(Invalid);
            b[HazardStages+n++]=Byte(v);
        }
    }
    if(const Json s=o.at("special")) {
        if(!s.object()) return fail(Invalid);
        for(Members m(s);m.next();) {
            unsigned i=0;
            while(i<8 && !m.name.is(rows[i].key)) ++i;
            if(i==8) return fail(Unknown);
            if(!m.value.string()) return fail(Invalid);
            if(m.value.is("off")) r.special[i]=0;
            else if(m.value.is(rows[i].a)) r.special[i]=1;
            else if(m.value.is(rows[i].b)) r.special[i]=2;
            else return fail(Unknown);
        }
    }
    if(r.special[8]!=1 && r.special[0]!=2) return fail(Invalid);
    return nullptr;
}
bool checkRules(MatchRules& r) {
    const Byte* b=r.main;
    if(b[Valid]!=1 || b[Style]>2 || b[Stocks]<1 || b[Stocks]>99 || b[Time]>99 || (b[Style]==2 && !b[Time]) ||
       b[Damage]<5 || b[Damage]>20 || b[Frequency]>6) return false;
    static const Byte flags[]={TeamAttack,Pause,Hazards,LCancel,Assist,StockControl};
    for(Byte i:flags) if(b[i]>1) return false;
    for(unsigned i=0;i<8 && b[HazardStages+i];++i)
        for(unsigned j=0;j<i;++j) if(b[HazardStages+i]==b[HazardStages+j]) return false;
    for(unsigned i=0;i<8;++i) if(r.special[i]>2) return false;
    if(!r.special[8]) r.special[8]=1;
    if(r.special[8]>5) return false;
    if(r.special[0]!=2) r.special[8]=1;
    if(r.icsFdClause>1) return false;
    for(Byte x:r.brawl) if(x>1) return false;
    return true;
}
void writeRules(JsonOut& o,const MatchRules& r) {
    const Byte* b=r.main;
    o.open('{').key("autoLCancel").flag(b[LCancel]);
    if(r.brawl[1]) o.key("damageGauge").flag(false);
    o.key("damageRatio").num(b[Damage]/10);           // tenths, as 1.5
    o.put('.'); o.put(char('0'+b[Damage]%10));
    if(b[HazardStages]) {
        o.key("hazardStages").open('[');
        for(unsigned i=0;i<8 && b[HazardStages+i];++i) o.num(b[HazardStages+i]);
        o.close(']');
    }
    o.key("hazards").flag(b[Hazards]).key("inputAssist").flag(b[Assist]).key("itemFrequency").num(b[Frequency]);
    o.key("itemSwitch").open('[');
    for(unsigned i=0;i<8;++i) o.num(b[Switch+i]);
    o.close(']');
    if(r.icsFdClause) o.key("icsFdClause").flag(true);
    if(r.ledgeGrabLimit) o.key("ledgeGrabLimit").num(r.ledgeGrabLimit);
    if(r.brawl[2]) o.key("mkStageClause").flag(true);
    o.key("pause").text(b[Pause]?"normal":"hold");
    if(r.brawl[0]) o.key("scoreDisplay").flag(true);
    bool any=false;
    for(unsigned i=0;i<8;++i) any=any || r.special[i];
    if(any) {
        o.key("special").open('{');
        for(unsigned i=0;i<8;++i) if(r.special[i]) o.key(rows[i].key).text(r.special[i]==1?rows[i].a:rows[i].b);
        o.close('}');
    }
    if(r.special[8]>1) o.key("staminaType").num(r.special[8]);
    if(b[StockControl]) o.key("stockControl").flag(true);
    o.key("stocks").num(b[Stocks]).key("style").text(styles[b[Style]<3?b[Style]:1]);
    o.key("teamAttack").flag(b[TeamAttack]).key("timeMinutes").num(b[Time]).close('}');
}
}
