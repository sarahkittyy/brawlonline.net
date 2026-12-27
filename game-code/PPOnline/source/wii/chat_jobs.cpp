#include "wii/chat_jobs.h"
namespace wii { namespace chat {
using namespace chatcrypto;
void run(Job& j,Random& random) {
    switch(j.kind) {
    case Kind::Identity: identityPublic(j.own,j.seed); break;
    case Kind::NewGroup:
        random.take(j.secret,32);
        groupPublic(j.own,j.secret);
        signGroupKey(j.sig,j.seed,j.identity,j.group,j.own);
        break;
    case Kind::CheckKey:
        j.ok=verifyGroupKey(j.idKey,j.sig,j.group,j.kx);
        j.paired=j.ok && pairKey(j.pair[0],j.secret,j.own,j.kx,j.group);
        wipe(j.secret,32);
        break;
    case Kind::Message: {
        const Open o=open(j.plain,j.pair[0],j.group,j.from,j.to[0],j.box[0],j.boxN[0]);
        wipe(j.pair,sizeof j.pair);
        j.got=o==Open::Box ? Got::Box : o==Open::Plain ? Got::Plain : j.plain.seq<=j.seq ? Got::Replay :
            !verifyMessage(j.idKey,j.plain.sig,j.group,j.from,j.plain.seq,j.plain.text,j.plain.n) ? Got::Signature : Got::Ok;
        break;
    }
    case Kind::Say:
        signMessage(j.sig,j.seed,j.identity,j.group,j.from,j.seq,j.text,j.textN);
        for(unsigned i=0;i<j.readers && i<3;++i) {
            byte nonce[24];
            random.take(nonce,24);
            j.boxN[i]=seal(j.box[i],j.pair[i],nonce,j.group,j.from,j.to[i],j.seq,j.sig,j.text,j.textN);
        }
        wipe(j.pair,sizeof j.pair);
        break;
    case Kind::SignKey:
        random.take(j.secret,32);
        groupPublic(j.own,j.secret);
        break;
    case Kind::SignOpen: {
        static const char group[]="wii-signin",nobody[]="00000000-0000-0000-0000-000000000000";
        byte key[32];
        j.ok=pairKey(key,j.secret,j.own,j.kx,group) && open(j.plain,key,group,nobody,nobody,j.box[0],j.boxN[0])==Open::Ok;
        wipe(key,sizeof key); wipe(j.secret,32);
        break;
    }
    case Kind::None: break;
    }
}
} }
