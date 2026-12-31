#pragma once
#include "wii/prediction.h"

namespace wii {
// Experimental capture and offline rewind. A page changed during warmup gets a private copy.
// Other pages are represented by a checksum and shared parity pages.
// On capture, subtract the new image. A bucket containing one changed page
// gives its XOR delta, which also cancels that page from the other buckets.
// Insufficient capacity or an undecodable group invalidates the window.
// Correction is experimental. Use disposable buffers or isolated emulator fixtures.
struct SparseUndo {
    using U=unsigned;
    using Byte=unsigned char;
    // Small-memory probes trade a second scan and fewer parity buckets
    // for room to retain high-change frames. Never accept an ambiguous set.
#if defined(WII_SPARSE_AUDIT)
    enum { Banks=3, Width=48, FastPages=6144, Page=128 };
#elif defined(BO_SPARSE_SMALL)
    enum { Page=256, Banks=3, Width=22, FastPages=0 };
#else
    enum { Page=256, Banks=3, Width=32, FastPages=2048 };
#endif
    enum { Buckets=Banks*Width, Slots=Prediction::Window };
    static_assert(sizeof(U)==4,"32 bit words required");
    struct Bucket { U count,index; };
#ifdef WII_SPARSE_AUDIT
    enum { Wide=64*Banks };
    U active=Buckets;
    U unresolved=0,reason=0;
    Bucket buckets[Wide];
#else
    static constexpr U active=Buckets;
    Bucket buckets[Buckets];
#endif
    U *checks,*parity,*copies,*fresh;
    Byte* log;
    U pages,hot,capacity,used,head,next,peak,unexpected;
    U lengths[Slots],coldBytes[Slots],hashes[Slots],ids[Slots],current;
    bool failed=true,ready=false;

    // Fold eight words per multiply. Alternate addition and XOR so
    // adjacent identical changes do not simply cancel.
    static U fold(U a,U word,U k) {
        if(k&1) a+=word; else a^=word;
        return (a<<5)|(a>>27);
    }
    static U hash(const U* p,U n) {
        U a=2166136261u;
        for(U i=0;i<n;i+=8) {
#if defined(WII_SPARSE_AUDIT) && defined(__clang__)
#pragma clang loop unroll(full)
#endif
            for(U k=0;k<8;++k) a=fold(a,p[i+k],k);
            a*=16777619u;
        }
        return a;
    }
    static U bucket(U page,U bank) {
#ifdef WII_SPARSE_AUDIT
        // Map distinct page IDs into three base-48 digits. Both
        // odd multiplies and the xor shifts permute the low 16 bits.
        U x=page&32767;
        x=((x^(x>>7))*4051)&65535;
        x=((x^(x>>5))*7133)&65535;
        x^=x>>8;
        // 65536 codes fit inside 48^3. Spread the high digit too.
        x=(x*4051)%(Width*Width*Width);
        U digit=bank==0?x:bank==1?x/Width:x/(Width*Width);
        return bank*Width+digit%Width;
#else
        U z=page+0x9e3779b9u*(1+bank);
        z=(z^(z>>16))*0x7feb352du;
        z=(z^(z>>15))*0x846ca68bu;
        return bank*Width+((z^(z>>16))%Width);
#endif
    }
    // Optional fixed layout for discontiguous test images. It must be
    // valid and unchanged from warmup through the last restore.
    U* const* mapped=nullptr;
    template<class T> T* pageAt(T* src,U p) const {
        // The scatter layout always exposes 1 KiB logical units.
        constexpr U per=256/Page;
        return mapped?mapped[p/per]+(p%per)*Page:src+p*Page;
    }
    U digest(const U* src,U pages) const {
        U v=2166136261u;
        for(U p=0;p<pages;++p) v=(v^hash(pageAt(src,p),Page))*16777619u;
        return v;
    }
    U position(U p,U bank) const {
#ifdef WII_SPARSE_AUDIT
        if(active==Wide) {
            U x=p&262143;
            x=((x^(x>>7))*4051)&262143;
            x=((x^(x>>5))*7133)&262143;
            x^=x>>8;
            return bank*64+((x>>(6*bank))&63);
        }
#endif
        return bucket(p,bank);
    }
    U addPage(U* bank,U p,const U* __restrict src) {
        U* __restrict a=bank+position(p,0)*Page;
        U* __restrict b=bank+position(p,1)*Page;
        U* __restrict c=bank+position(p,2)*Page;
        U v=2166136261u;
        for(U i=0;i<Page;i+=8) {
#if defined(WII_SPARSE_AUDIT) && defined(__clang__)
#pragma clang loop unroll(full)
#endif
            for(U k=0;k<8;++k) {
                U x=src[i+k];
                v=fold(v,x,k);
                a[i+k]^=x;
                b[i+k]^=x;
                c[i+k]^=x;
            }
            v*=16777619u;
        }
        return v;
    }
    void toggle(U p,bool add) {
        for(U i=0;i<Banks;++i) {
            auto& b=buckets[position(p,i)];
            if(add) ++b.count; else --b.count;
            b.index^=p;
        }
    }
    bool isHot(U p) const { return checks[p]<hot; }
    // Mix the high bit into the retained bits before reserving it for
    // the cold-page marker. A bare OR hides bit 26 of the last word.
    static U mark(U v) { return (v^(v>>16))|0x80000000u; }
    static U tag(const U* src) { return mark(hash(src,Page)); }
    // The first scan has already indexed every cold page. Rebuild only
    // the overwritten parity and hot data. The fold result is unused.
    void seed(const U* src) {
        for(U j=0;j<active*Page;++j) parity[j]=0;
        for(U i=0;i<pages;++i) {
            const U* in=pageAt(src,i);
            if(isHot(i)) {
                U* out=copies+checks[i]*Page;
                for(U j=0;j<Page;++j) out[j]=in[j];
            } else {
                addPage(parity,i,in);
            }
        }

    }
    // Both passes precede the first speculative input. No training trace
    // needs to be retained while the next image is produced.
    bool warm(const U* src,U words,U* pool,U poolWords) {
        failed=true;
        ready=false;
#ifdef WII_SPARSE_AUDIT
        active=Buckets;
#endif
        if(!src || !pool || !words || words%Page || words/Page>65535 ||
           poolWords>0x3fffffffu || poolWords<=words/Page+active*Page) return false;
        pages=words/Page;
        checks=pool;
        parity=pool+pages;
        copies=parity+active*Page;
        capacity=poolWords-pages-active*Page;
        for(U i=0;i<pages;++i) checks[i]=tag(pageAt(src,i));
        ready=true;
        return true;
    }
    bool start(const U* src) {
        if(!src || !ready || !pages) return false;
        ready=false;
        hot=0;
        for(U i=0;i<pages;++i)
            if(checks[i]!=tag(pageAt(src,i))) checks[i]=hot++;
#ifdef WII_SPARSE_AUDIT
        // A quiet warmup leaves more unmirrored pages that can start
        // changing together. Spend spare copy space on wider parity banks.
        if(pages>2048 && hot<216 && capacity>(hot+2*Wide-Buckets)*Page) {
            U extra=(Wide-Buckets)*Page;
            copies+=extra;
            capacity-=extra;
            active=Wide;
        }
#endif
        if(capacity<=hot*Page) return false;
        log=(Byte*)(copies+hot*Page);
        capacity=(capacity-hot*Page)*4;
        // On small images retain the new parity as we scan, trading
        // 96 KiB for a second pass over the unchanged pages.
        fresh=nullptr;
        if(pages<=FastPages && capacity>active*Page*4) {
            fresh=(U*)log;
            log+=active*Page*4;
            capacity-=active*Page*4;
        }
        used=head=next=peak=unexpected=0;
        for(U i=0;i<Slots;++i) { ids[i]=~0u; lengths[i]=0; }
        seed(src);
        current=digest(src,pages);
        failed=false;
        return true;
    }
    void put(U value,U bytes) {
        while(bytes--) {
            log[head]=Byte(value);
            value>>=8;
            if(++head==capacity) head=0;
            ++used;
        }
    }
    bool record(U page,const U* delta) {
        for(U j=0;j<Page;j+=16) {
            U flags=0,count=0;
            for(U k=0;k<16;++k) {
                U x=delta[j+k];
                U code=x>0xffffff?3:x>0xffff?2:x?1:0;
                flags|=code<<(2*k);
                if(code) count+=code+1;
            }
            if(!flags) continue;
            if(capacity-used<7+count) return false;
            put(page*(Page/16)+j/16,3);
            put(flags,4);
            for(U k=0;k<16;++k) {
                U code=(flags>>(2*k))&3;
                if(code) put(delta[j+k],code+1);
            }
        }
        return true;
    }
    // Hot pages are consecutive in copies. Compress their XORs using
    // word runs. The parity buffer is free between peeling and reseeding.
    // 0..63 zeros, 64..127 literals, 128..255 prior run + 16-bit distance.
    bool pack() {
        const U n=hot*Page;
        U* dict=parity;
        constexpr U entries=16384;
        static_assert(entries<=Buckets*Page,"temporary table must fit");
        for(U j=0;j<entries;++j) dict[j]=~0u;
        U literals=0;
        for(U i=0;i<n;) {
            U count=0,distance=0;
            if(!copies[i]) {
                while(count<64 && i+count<n && !copies[i+count]) ++count;
            } else {
                U key=(copies[i]*0x9e3779b9u)>>18;
                U prev=dict[key];
                dict[key]=i;
                if(prev<i && i-prev<=65535 && copies[prev]==copies[i]) {
                    distance=i-prev;
                    while(count<129 && i+count<n && copies[i+count]==copies[prev+count]) ++count;
                    if(count<2) count=0;
                }
            }
            if(!count) {
                ++i;
                if(++literals<64 && i<n) continue;
            }
            if(literals) {
                if(capacity-used<1+4*literals) return false;
                put(63+literals,1);
                // Literal runs stay in native word order within this
                // private ring. memcpy also handles unaligned records.
                U bytes=4*literals;
                const Byte* in=(const Byte*)(copies+i-literals);
                used+=bytes;
                while(bytes) {
                    U span=capacity-head;
                    if(span>bytes) span=bytes;
                    U k=0;
                    for(;k+4<=span;k+=4) __builtin_memcpy(log+head+k,in+k,4);
                    for(;k<span;++k) log[head+k]=in[k];
                    in+=span;
                    bytes-=span;
                    head+=span;
                    if(head==capacity) head=0;
                }
                literals=0;
            }
            if(!count) continue;
            if(capacity-used<(distance?3u:1u)) return false;
            if(distance) {
                put(126+count,1);
                put(distance,2);
            } else put(count-1,1);
            i+=count;
        }
        return true;
    }
    bool unpack(U& pos,U left) {
        U n=hot*Page,i=0;
        while(left) {
            U code=get(pos,1);
            --left;
            U count=code>=128?code-126:(code%64)+1;
            if(count>n-i) return false;
            if(code>=128) {
                if(left<2) return false;
                U distance=get(pos,2);
                if(!distance || distance>i) return false;
                left-=2;
                while(count--) { copies[i]=copies[i-distance]; ++i; }
            } else if(code>=64) {
                if(left<4*count) return false;
                left-=4*count;
                U bytes=count*4;
                Byte* out=(Byte*)(copies+i);
                i+=count;
                while(bytes) {
                    U span=capacity-pos;
                    if(span>bytes) span=bytes;
                    U k=0;
                    for(;k+4<=span;k+=4) __builtin_memcpy(out+k,log+pos+k,4);
                    for(;k<span;++k) out[k]=log[pos+k];
                    out+=span;
                    bytes-=span;
                    pos+=span;
                    if(pos==capacity) pos=0;
                }
            } else while(count--) copies[i++]=0;
        }
        return i==n;
    }
    // Normal captures record cold deltas. A pending correction can
    // undo them directly on a disposable image before it is committed.
    bool peel(U pending,U* image,U* verified=nullptr) {
#ifdef WII_SPARSE_AUDIT
        reason=1;
        unresolved=pending;
#endif
        unexpected+=pending;
        while(pending) {
            U before=pending;
            for(U i=0;i<active;++i) if(buckets[i].count==1) {
                U p=buckets[i].index;
                if(p>=pages || isHot(p)) return false;
                U* delta=parity+i*Page;
                if(image) {
                    U* out=pageAt(image,p);
                    for(U j=0;j<Page;++j) out[j]^=delta[j];
                    if(verified) verified[p]=hash(out,Page);
                } else if(!record(p,delta)) return false;
                for(U bank=0;bank<Banks;++bank) {
                    U other=position(p,bank);
                    if(other!=i)
                        for(U j=0;j<Page;++j) parity[other*Page+j]^=delta[j];
                }
                for(U j=0;j<Page;++j) delta[j]=0;
                toggle(p,false);
                --pending;
            }
            if(pending==before) {
#ifdef WII_SPARSE_AUDIT
                reason=2;
                unresolved=pending;
#endif
                return false;
            }
        }
#ifdef WII_SPARSE_AUDIT
        reason=3;
#endif
        for(U i=0;i<active*Page;++i) if(parity[i]) return false;
#ifdef WII_SPARSE_AUDIT
        reason=4;
#endif
        return true;
    }
    // The caller already knows it must rewind. The incoming image is
    // one simulation tick beyond next, not yet appended to the ring.
    // Reconstruct next from the retained hot pages and parity. Only
    // accept it if its digest matches the last committed endpoint.
    // Failure invalidates both journal and scratch image.
    bool restorePending(U* image,U target) {
        if(failed || !image || target>next || next-target>=Slots) return false;
        if(!cancelStep(image)) return false;
        if(target==next) return true;
        failed=true;
        return rewindChecked(image,target);
    }
    // A failed cancellation leaves the image unusable. Stop the fixture.
    // With no historical records, reuse the empty log for page hashes.
    // Keep the endpoint parity intact in its own bank. Only recovered
    // pages require a second hash, even when several share buckets.
    bool cancelEndpoint(U* image) {
        if(failed || !image || used) return false;
        if(!fresh || capacity/4<pages) return cancelStep(image);
        failed=true;
        U* verified=(U*)log;
        for(U i=0;i<active*Page;++i) fresh[i]=parity[i];
        U* saved=parity;
        parity=fresh;
        U pending=0;
        for(auto& b:buckets) b={0,0};
        for(U p=0;p<pages;++p) {
            U* in=pageAt(image,p);
            if(isHot(p)) {
                const U* old=copies+checks[p]*Page;
                for(U j=0;j<Page;++j) in[j]=old[j];
                verified[p]=hash(in,Page);
            } else {
                verified[p]=addPage(parity,p,in);
                if(mark(verified[p])!=checks[p]) {
                    toggle(p,true);
                    ++pending;
                }
            }
        }
        bool ok=peel(pending,image,verified);
        parity=saved;
        if(!ok) return false;
        U v=2166136261u;
        for(U p=0;p<pages;++p) v=(v^verified[p])*16777619u;
        failed=v!=current;
        return !failed;
    }
    bool cancelStep(U* image) {
        if(failed || !image) return false;
        failed=true;
        U pending=0;
        for(auto& b:buckets) b={0,0};
        for(U p=0;p<pages;++p) {
            U* in=pageAt(image,p);
            if(isHot(p)) {
                const U* old=copies+checks[p]*Page;
                for(U j=0;j<Page;++j) in[j]=old[j];
            } else if(mark(addPage(parity,p,in))!=checks[p]) {
                toggle(p,true);
                ++pending;
            }
        }
        if(!peel(pending,image)) return false;
        // Peeling left zero parity. Rebuild it and verify next in the
        // same pass, then use the already checked image for older logs.
        U v=2166136261u;
        for(U p=0;p<pages;++p) {
            const U* in=pageAt(image,p);
            U value=isHot(p)?hash(in,Page):addPage(parity,p,in);
            v=(v^value)*16777619u;
        }
        if(v!=current) return false;
        failed=false;
        return true;
    }
    // Replace a confirmed endpoint without retaining already settled
    // frames. The caller must never advance over unconfirmed input.
    // This is independent of the seven-slot historical capture path.
    bool checkpoint(const U* src) {
        if(!src || failed || next>=0x40000000u || used) return false;
        for(U i=0;i<active*Page;++i) parity[i]=0;
        U sum=2166136261u;
        for(U p=0;p<pages;++p) {
            const U* in=pageAt(src,p);
            U v;
            if(isHot(p)) {
                U* dest=copies+checks[p]*Page;
                for(U j=0;j<Page;++j) dest[j]=in[j];
                v=hash(in,Page);
            } else {
                v=addPage(parity,p,in);
                checks[p]=mark(v);
            }
            sum=(sum^v)*16777619u;
        }
        for(U i=0;i<Slots;++i) ids[i]=~0u;
        current=sum;
        ++next;
        return true;
    }
    bool capture(const U* src) {
        if(!src || failed || next>=0x40000000u) return false;
        failed=true;
#ifdef WII_SPARSE_AUDIT
        // Initial demand and later bursts can both exhaust the ring.
        // Reclaim the extra parity storage while the log is still valid.
        if(fresh && next && ((next<Slots && used/next>capacity/Slots) ||
                             (next>=Slots && capacity-used<24576))) {
            U n=active*Page;
            U* first=copies-n;
            if(parity!=first) {
                for(U i=0;i<n;++i) first[i]=parity[i];
                parity=first;
            }
            fresh=nullptr;
            Byte* old=log;
            log-=4*n;
            // The end address stays fixed. If the valid bytes wrap,
            // slide just the prefix to the new base, low to high.
            if(head<used) {
                U i=0;
                for(;i+4<=head;i+=4) __builtin_memcpy(log+i,old+i,4);
                for(;i<head;++i) log[i]=old[i];
            } else head+=4*n;
            capacity+=4*n;
        }
#endif
        U slot=next%Slots;
        used-=lengths[slot];
        U prior=used;
        hashes[slot]=current;
        U pending=0, sum=2166136261u;
        if(fresh) for(U i=0;i<active*Page;++i) fresh[i]=0;
        for(auto& b:buckets) b={0,0};
        for(U p=0;p<pages;++p) {
            const U* in=pageAt(src,p);
            bool mirrored=isHot(p);
            U value=mirrored?hash(in,Page):addPage(fresh?fresh:parity,p,in);
            sum=(sum^value)*16777619u;
            if(mirrored) {
                U* old=copies+checks[p]*Page;
                for(U j=0;j<Page;++j) old[j]^=in[j];
            } else {
                value=mark(value);
                if(checks[p]!=value) { toggle(p,true); ++pending; }
                checks[p]=value;
            }
        }
        if(fresh) for(U i=0;i<active*Page;++i) parity[i]^=fresh[i];
        if(!peel(pending,nullptr)) return false;
        coldBytes[slot]=used-prior;
        if(!pack()) return false;
        lengths[slot]=used-prior;
        ids[slot]=next++;
        if(used>peak) peak=used;
        if(fresh) {
            U* old=parity;
            parity=fresh;
            fresh=old;
            for(U p=0;p<pages;++p) if(isHot(p)) {
                U* out=copies+checks[p]*Page;
                const U* in=pageAt(src,p);
                for(U i=0;i<Page;++i) out[i]=in[i];
            }
        } else seed(src);
        current=sum;
        failed=false;
        return true;
    }
    U get(U& pos,U bytes) const {
        U x=0;
        for(U i=0;i<bytes;++i) {
            x|=U(log[pos])<<(8*i);
            if(++pos==capacity) pos=0;
        }
        return x;
    }
    bool restore(U* image,U target) {
        if(failed || !image || target>=next || next-target>Slots ||
           digest(image,pages)!=current) return false;
        failed=true;
        return rewindChecked(image,target);
    }
private:
    bool rewindChecked(U* image,U target) {
        for(U i=target;i<next;++i) if(ids[i%Slots]!=i) return false;
        while(next>target) {
            U slot=(--next)%Slots, left=lengths[slot];
            head=(head+capacity-left)%capacity;
            U pos=head;
            if(coldBytes[slot]>left) return false;
            left=coldBytes[slot];
            while(left) {
                if(left<7) return false;
                U index=get(pos,3)*16,flags=get(pos,4);
                U page=index/Page;
                if(!flags || page>=pages || isHot(page)) return false;
                // Undo the corresponding stripe contributions along with
                // the game page. This preserves parity without a full rebuild.
                U base[Banks];
                for(U bank=0;bank<Banks;++bank)
                    base[bank]=position(page,bank)*Page+index%Page;
                left-=7;
                for(U j=0;j<16;++j) {
                    U code=(flags>>(2*j))&3;
                    if(code) {
                        if(left<code+1) return false;
                        U x=get(pos,code+1);
                        pageAt(image,page)[index%Page+j]^=x;
                        for(U bank=0;bank<Banks;++bank) parity[base[bank]+j]^=x;
                        left-=code+1;
                    }
                }
            }
            if(!unpack(pos,lengths[slot]-coldBytes[slot])) return false;
            for(U p=0;p<pages;++p) if(isHot(p)) {
                const U* delta=copies+checks[p]*Page;
                U* out=pageAt(image,p);
                for(U j=0;j<Page;++j) out[j]^=delta[j];
            }

            used-=lengths[slot];
            lengths[slot]=0;
            ids[slot]=~0u;
        }
        // Only the target is observable. Require the digest at both
        // endpoints, and refresh the index for continued simulation.
        current=2166136261u;
        for(U p=0;p<pages;++p) {
            const U* in=pageAt(image,p);
            U value=hash(in,Page);
            current=(current^value)*16777619u;
            if(isHot(p)) {
                U* out=copies+checks[p]*Page;
                for(U j=0;j<Page;++j) out[j]=in[j];
            } else checks[p]=mark(value);
        }
        if(current!=hashes[target%Slots]) return false;
        failed=false;
        return true;
    }
};
}
