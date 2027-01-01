#pragma once
// The Wii signs in over HTTPS using the same endpoints the
// PC launcher does (POST /v1/auth/login, GET /v1/me/user-json, POST /v1/auth/logout), or with a code the player enters
// on brawlonline.net/wii/signin (POST /v1/auth/wii/start and /poll), and stores the profile where
// and how the launcher stores it (Project+/pf/plugins/bo-player.bin, wii_card's profile.rs). The password and the
// session token live only in this file's buffers, go only to Brawl Online, and are wiped as soon as they are used:
// never on the card, the TV, channel.txt, a report or a log.
#include <wiikeyboard/keyboard.h>
#include "signin_core.h"
namespace signin {
// ---- where the account goes: the Project+ drive findMedia verified (null: none)
static const char* drive=nullptr;
static bool linked=false;
static char who[80];   // "NAME   CODE" of the linked account, for Options

// SHA-256 of a whole file. False: unreadable.
static bool digestFile(const char* path,Byte out[32]) {
    FILE* f=fopen(path,"rb");
    if(!f) return false;
    static Byte chunk[4096];
    mbedtls_sha256_context ctx;
    mbedtls_sha256_init(&ctx);
    bool ok=!mbedtls_sha256_starts_ret(&ctx,0);
    while(ok) {
        auto n=fread(chunk,1,sizeof chunk,f);
        if(!n) break;
        ok=!mbedtls_sha256_update_ret(&ctx,chunk,n);
    }
    ok=ok && feof(f) && !ferror(f) && !mbedtls_sha256_finish_ret(&ctx,out);
    mbedtls_sha256_free(&ctx);
    fclose(f);
    return ok;
}
// companion/wii_account.py build_key, with its checks and lists.
static const char* const sdLoaders[]={"2e03afac0c83289660f6d3c25ba32b1fc0c1c83aadaf378e3b88a182d74e9edd",
                                      "3f14eb507e0b236547a4d261ce633c7d61ac358bec486c5b4c203d3716fa3cc4"};
static const char* const appLoaders[]={"ccf42b99dc2d25b7b18886c3843441c4a8fed227244cc0e2860ccdd0874d4e08",
                                       "68d761c2549119419156766d90382a1fe227c3daacb5f6c43c45ebef9d363130"};
static const char sdCode[]="bd3ecff31f6e44e94d191dd8d6e4ea8c15736234f038872b60bdf7c81dbfe525";
static const char* const usbCodes[]={
    "5f2ddcb774445a79995492d1f441adcd22c47d74a578143ce18e5bfbcd6bfb03","d2f2223e631f0cb81ef5e2c0a25d2f835204ef1d9975681e9e3eac9dadb0a0d5",
    "68803b76f9175a74f2e7ed561e509c05e3e410934b32a25c593eceec0ee130f1","f61e336adf6f3fbfc09870bcaac520a744eb05bda52bcf1ad120bcc3773c42d1",
    "d0debe3aa66c867965e85f2566f21cf5367d21d4f9c9226b8b355f52a8f3e3ae","61e8f0bd74a569bfd517a3b0fa5c166902567de5042f9089e687bf0b35c97423",
    "6a236720995dc8c14c03dfa7755b0e79cd82ae28a1c63b840033cfef26e47add","3e66dcbd8668f01839073d32890c21bb81f29b9084077bb18629cad4f9a52034",
    "d48782e2aa8fad3f98c74538e0e4c5092a438eca4d58882ae2e450502b07607d","f2d5250a4c2a25150b234e40b60ebb8f85e144a394bba9e8a70d3dc05bb2db00"};
static const char* gameKeyFor(const char* d,char key[42]) {
    char path[96],boot[65],digests[4][65];
    Byte sha[32];
    snprintf(path,sizeof path,"%s:/apps/brawl-wii-check/loader.dol",d);
    const bool integrated=exists(path);
    if(integrated) {
        if(!digestFile(path,sha)) return "Check the Brawl Online for Wii loader on this drive.";
        toHex(sha,32,boot);
        if(strcmp(boot,sdLoaders[0]) && strcmp(boot,sdLoaders[1])) return "Check the Brawl Online for Wii loader on this drive.";
    } else {
        snprintf(path,sizeof path,"%s:/apps/project+/boot.dol",d);
        if(!digestFile(path,sha)) return "Choose the Project+ 3.2.1 Wii drive.";
        toHex(sha,32,boot);
        if(strcmp(boot,appLoaders[0]) && strcmp(boot,appLoaders[1])) return "Choose the Project+ 3.2.1 Wii drive.";
    }
    const bool usb=!strcmp(boot,sdLoaders[1]);
    const char* names[4];
    for(unsigned i=0;i<4;++i) {
        snprintf(path,sizeof path,"%s:/Project+/%s",d,codeFiles[i]);
        if(exists(path)) {
            if(!digestFile(path,sha)) return "Cannot read the Project+ codes. Check the drive.";
            toHex(sha,32,digests[i]);
        } else strcpy(digests[i],"-");
        names[i]=digests[i];
    }
    bool allowed=false;
    if(usb) { for(const char* c:usbCodes) allowed|=!strcmp(digests[2],c); }
    else allowed=!strcmp(digests[2],sdCode);
    if(strcmp(digests[0],"-") || !allowed) return "Use the matching Project+ 3.2.1 Wii codes and loader.";
    char text[400];
    const unsigned n=buildKeyText(boot,names,text,sizeof text);
    if(!n || mbedtls_sha256_ret((const Byte*)text,n,sha,0)) return "Cannot check the Project+ files.";
    gameKey(sha,key);
    return nullptr;
}
static void path(char* out,unsigned n,const char* name) { snprintf(out,n,"%s:/Project+/pf/plugins/%s",drive,name); }
// Written beside it and read back first, so that a pulled card leaves no half of a profile.
static const char* save(const UserJson& u,const char* game) {
    char file[96],temp[96],plugin[96];
    path(file,sizeof file,"bo-player.bin"); path(temp,sizeof temp,"bo-player.new"); path(plugin,sizeof plugin,"PPOnline.rel");
    char test[96];
    path(test,sizeof test,"bo-test.bin");
    if(exists(test) || !exists(plugin)) return "Install the signed Wii game plugin first.";
    alignas(32) static Byte data[ProfileSize],back[ProfileSize];
    const char* issue="Cannot save on the card. Check its connection and space.";
    if(encodeProfile(u,game,data) && ((wii::PlayerProfile*)data)->valid()) {
        remove(temp);
        if(writeExact(temp,data,ProfileSize) && readExact(temp,back,ProfileSize) && !memcmp(back,data,ProfileSize)) {
            remove(file);
            if(!rename(temp,file) && readExact(file,back,ProfileSize) && !memcmp(back,data,ProfileSize)) {
                issue=nullptr;
                chatkey::ensure(drive,*(const wii::PlayerProfile*)data);   // as a card made signed in: no failed link without it
            }
        }
        remove(temp);
    } else issue="This profile does not fit the Wii account format.";
    wipe(data,sizeof data); wipe(back,sizeof back);
    return issue;
}
// Options > Account: only a real profile is removed. bo-chat.bin stays (this install's chat identity, as Unlink).
static bool signOut() {
    if(!drive) return false;
    char file[96];
    path(file,sizeof file,"bo-player.bin");
    alignas(32) static wii::PlayerProfile p;
    bool ok=readExact(file,(Byte*)&p,sizeof p) && p.valid() && !remove(file);
    p.clear();
    return ok;
}

// ---- Brawl Online over HTTPS: the PC launcher's requests (launcher/src/accounts/client.ts), this client's name
static const char* const apiHost=direct::host;
static char answer[4096];   // a sign-in answer is under 1.5 KB, user-json under 0.5 KB
static unsigned answerLength;
static int failStage;
static bool complete(const char* b,unsigned n) {
    unsigned end=0;
    for(unsigned i=3;i<n;++i) if(b[i-3]=='\r' && b[i-2]=='\n' && b[i-1]=='\r' && b[i]=='\n') { end=i+1; break; }
    if(!end) return false;
    for(unsigned i=0;i+18<end;++i) {
        if((b[i]=='C'||b[i]=='c') && !strncasecmp(b+i,"content-length:",15)) return n-end>=unsigned(atoi(b+i+15));
        if((b[i]=='T'||b[i]=='t') && !strncasecmp(b+i,"transfer-encoding:",18))
            return n-end>=5 && !memcmp(b+n-5,"0\r\n\r\n",5);
    }
    return false;
}
// The answer's status, or 0 when nothing usable came (failStage says where). The answer stays in `answer`
// until the caller wipes it. `token` and `body` are never kept or shown. `file`: a bug report's zip as the body (report.h).
struct Upload { const Byte* data; unsigned size; const char* token; };
static int ask(const char* method,const char* where,const char* token,const char* body,const Upload* file) {
    wipe(answer,sizeof answer); answerLength=0;
    failStage=1;
    const uint32_t to=online::address();
    if(!to) { if(online::up) failStage=2; return 0; }
    failStage=3;
    int fd=online::open(to);
    if(fd<0) return 0;
    struct End { int fd; ~End(){net_close(fd);} } end{fd};
    static char head[700];
    // Failed writes and TLS errors also leave record data in the shared buffers.
    struct EraseRecords {
        ~EraseRecords() {
            wipe(head,sizeof head);
            wipe(direct::buffer,sizeof direct::buffer);
            wipe(&direct::client,sizeof direct::client);
            wipe(&direct::stream,sizeof direct::stream);
        }
    } eraseRecords;
    const unsigned bodyLength=file?file->size:body?strlen(body):0;
    int n=snprintf(head,sizeof head,"%s %s HTTP/1.1\r\nHost: %s\r\nAccept: application/json\r\nUser-Agent: brawl-online-wii/%u\r\n"
        "Accept-Encoding: identity\r\nConnection: close\r\n",method,where,apiHost,Build);
    if(token) n+=snprintf(head+n,sizeof head-n,"Authorization: Bearer %s\r\n",token);
    if(file) n+=snprintf(head+n,sizeof head-n,"X-Upload-Token: %s\r\nContent-Type: application/zip\r\nContent-Length: %u\r\n\r\n",file->token,bodyLength);
    else if(body) n+=snprintf(head+n,sizeof head-n,"Content-Type: application/json\r\nContent-Length: %u\r\n\r\n",bodyLength);
    else n+=snprintf(head+n,sizeof head-n,"%s\r\n",strcmp(method,"POST")?"":"Content-Length: 0\r\n");
    if(n<=0 || unsigned(n)>=sizeof head) { wipe(head,sizeof head); return 0; }
    br_ssl_client_init_full(&direct::client,&direct::cert,wii_roots,wii_root_count);
    failStage=4;
    direct::setTime();
    br_ssl_engine_set_buffer(&direct::client.eng,direct::buffer,sizeof direct::buffer,1);
    Byte seed[32];
    if(!entropy::seed(seed)) { wipe(head,sizeof head); return 0; }
    br_ssl_engine_inject_entropy(&direct::client.eng,seed,sizeof seed);   // before the reset, which needs it
    wipe(seed,sizeof seed);
    if(!br_ssl_client_reset(&direct::client,apiHost,0)) { failStage=100+br_ssl_engine_last_error(&direct::client.eng); wipe(head,sizeof head); return 0; }
    br_sslio_init(&direct::stream,&direct::client.eng,direct::receive,&fd,direct::send,&fd);
    bool sent=!br_sslio_write_all(&direct::stream,head,n) && (!bodyLength || !br_sslio_write_all(&direct::stream,file?(const void*)file->data:body,bodyLength)) &&
              !br_sslio_flush(&direct::stream);
    wipe(head,sizeof head);
    if(!sent) { failStage=100+br_ssl_engine_last_error(&direct::client.eng); return 0; }
    failStage=5;
    for(;;) {
        int k=br_sslio_read(&direct::stream,answer+answerLength,sizeof answer-1-answerLength);
        if(k<=0) break;
        answerLength+=k;
        if(answerLength>=sizeof answer-1 || complete(answer,answerLength)) break;
    }
    br_sslio_close(&direct::stream);
    // The engine keeps the last records (the token, the password) in its buffer: gone with the connection.
    wipe(direct::buffer,sizeof direct::buffer);
    Answer a;
    failStage=6;
    if(!parseAnswer(answer,answerLength,a)) { wipe(answer,sizeof answer); return 0; }
    failStage=0;
    memmove(answer,a.body,a.length);
    wipe(answer+a.length,sizeof answer-a.length);
    answerLength=a.length;
    return a.status;
}
// Again when only the date was wrong: the handshake failed then, and nothing of the request had been sent.
static int call(const char* method,const char* where,const char* token,const char* body,const Upload* file=nullptr) {
    const int status=ask(method,where,token,body,file);
    return status || !direct::timeWasWrong(failStage)?status:ask(method,where,token,body,file);
}
static void networkText(char* out,unsigned n) {
    snprintf(out,n,failStage==1?"Check the Wii's internet settings.":failStage==2?"Cannot find Brawl Online. Check DNS or network.":
        failStage==3?"Cannot reach Brawl Online. Check Wi-Fi.":failStage==4?"Check the Wii's date and time, then retry.":
        failStage>=100?"Secure connection failed (%d). Check the Wii's date and time.":"Brawl Online did not answer. Try again.",failStage-100);
}

// ---- the sign-in itself. True: bo-player.bin holds the account. `message` says what happened, for the TV.
static char message[128];
static void (*progress)(const char*)=nullptr;
// A fetched profile onto the card. False: `message` says why.
static bool keep(const UserJson& user,const char* game) {
    if(progress) progress("Saving your account on this Wii...");
    if(const char* issue=save(user,game)) { snprintf(message,sizeof message,"%s",issue); return false; }
    snprintf(message,sizeof message,"Signed in as %s   %s",user.displayName,user.connectCode);
    snprintf(who,sizeof who,"%s   %s",user.displayName,user.connectCode);
    linked=true;
    return true;
}
static bool signIn(char* email,char* password) {
    message[0]=0;
    char game[42];
    if(!drive) { snprintf(message,sizeof message,"Check Project+ on the USB or SD first."); wipe(password,strlen(password)); return false; }
    if(const char* issue=gameKeyFor(drive,game)) { snprintf(message,sizeof message,"%s",issue); wipe(password,strlen(password)); return false; }
    static char body[700],token[160];
    static UserJson user;
    char e[260]={},p[260]={};
    const bool fits=jsonEscape(email,e,sizeof e) && jsonEscape(password,p,sizeof p);
    wipe(password,strlen(password));
    if(!fits || !*e || !*p) { wipe(p,sizeof p); snprintf(message,sizeof message,"Enter your email and password."); return false; }
    snprintf(body,sizeof body,"{\"email\":\"%s\",\"password\":\"%s\"}",e,p);
    wipe(p,sizeof p);
    if(progress) progress("Signing in to Brawl Online...");
    int status=call("POST","/v1/auth/login",nullptr,body);
    wipe(body,sizeof body);
    bool ok=false;
    if(!status) networkText(message,sizeof message);
    else if(status!=200) errorText(status,answer,answerLength,message,sizeof message);
    else if(!jsonString(answer,answerLength,"sessionToken",token,sizeof token) || !token[0])
        snprintf(message,sizeof message,"Brawl Online did not return a session. Try again.");
    else {
        wipe(answer,sizeof answer);
        if(progress) progress("Getting your Brawl Online profile...");
        status=call("GET","/v1/me/user-json",token,nullptr);
        const char* issue=nullptr;
        if(!status) networkText(message,sizeof message);
        else if(status!=200) errorText(status,answer,answerLength,message,sizeof message);
        else if((issue=readUser(answer,answerLength,user))) snprintf(message,sizeof message,"%s",issue);
        else ok=true;
        wipe(answer,sizeof answer);
        // The session was only for this: end it (as the PC's sign out) whatever happened, then forget it.
        if(progress) progress("Closing the sign-in session...");
        call("POST","/v1/auth/logout",token,nullptr);
        wipe(answer,sizeof answer);
    }
    wipe(token,sizeof token);
    wipe(answer,sizeof answer);
    if(ok) ok=keep(user,game);
    wipe(&user,sizeof user);
    return ok;
}

// ---- with a code (accounts' wii_signin.rs): the server gives this Wii 6 digits for the TV and a secret of its own; once
// the player entered the digits on the website, logged in there, the secret brings their profile. A thread does the
// asking, so the screen still takes buttons; nothing else uses call() while it runs.
namespace code {
enum State : int { Getting, Shown, Got, Failed };
static volatile int state=Getting;
static volatile bool stop=false;
static char digits[7],failure[128];
static UserJson user;
static char game[42];
static Qr qr;
static bool qrOk=false;
static lwp_t thread=LWP_THREAD_NULL;
static void rest(unsigned ms) { for(unsigned t=0;t<ms && !stop;t+=50) usleep(50*1000); }
static void fail() { state=Failed; }
static void* work(void*) {
    static char secret[80],body[110];
    // A code lasts 10 minutes, then the next one shows by itself; after half an hour nobody is there any more.
    for(unsigned round=0;round<3 && !stop;++round) {
        state=Getting;
        int s=call("POST","/v1/auth/wii/start",nullptr,"{}");
        const bool got=s==200 && jsonString(answer,answerLength,"code",digits,sizeof digits) && strlen(digits)==6 &&
                       jsonString(answer,answerLength,"secret",secret,sizeof secret) && secret[0];
        if(!got) {
            if(!s) networkText(failure,sizeof failure);
            else if(s==200) snprintf(failure,sizeof failure,"Brawl Online did not return a code. Try again.");
            else errorText(s,answer,answerLength,failure,sizeof failure);
            wipe(answer,sizeof answer); wipe(secret,sizeof secret);
            fail();
            return nullptr;
        }
        wipe(answer,sizeof answer);
        char link[64];
#ifdef BENCH
        snprintf(link,sizeof link,"http://" BENCH_SITE "/wii/signin/#%s",digits);
#else
        snprintf(link,sizeof link,"https://%s/wii/signin/#%s",apiHost,digits);
#endif
        qrOk=qrEncode(link,qr);
        state=Shown;
        for(unsigned misses=0;;) {
            rest(3000);
            if(stop) break;
            snprintf(body,sizeof body,"{\"secret\":\"%s\"}",secret);
            s=call("POST","/v1/auth/wii/poll",nullptr,body);
            wipe(body,sizeof body);
            const char* issue=nullptr;
            if(s==200 && !(issue=readUser(answer,answerLength,user))) { wipe(answer,sizeof answer); wipe(secret,sizeof secret); state=Got; return nullptr; }
            if(s==202) { misses=0; continue; }
            if(s==404) break;                         // it ran out, or the server started again
            // Wi-Fi drops and a busy server pass; anything else is an answer.
            if((!s || s==429 || s>=500) && ++misses<6) continue;
            if(!s) networkText(failure,sizeof failure);
            else if(issue) snprintf(failure,sizeof failure,"%s",issue);
            else errorText(s,answer,answerLength,failure,sizeof failure);
            wipe(answer,sizeof answer); wipe(secret,sizeof secret);
            fail();
            return nullptr;
        }
        wipe(answer,sizeof answer); wipe(secret,sizeof secret);
    }
    snprintf(failure,sizeof failure,"This code ran out.");
    fail();
    return nullptr;
}
static void begin() {
    failure[0]=0; stop=false; state=Getting; qrOk=false;
    const char* issue=drive?gameKeyFor(drive,game):"Check Project+ on the USB or SD first.";
    if(issue) snprintf(failure,sizeof failure,"%s",issue);
    // Below the menu's own thread (64): it draws first.
    else if(LWP_CreateThread(&thread,work,nullptr,nullptr,64*1024,40)>=0) return;
    else { thread=LWP_THREAD_NULL; snprintf(failure,sizeof failure,"Low memory. Restart your Wii."); }
    fail();
}
// Waits for a request under way: a second or two, the connection's own limits at worst.
static void end() {
    stop=true;
    if(thread!=LWP_THREAD_NULL) { LWP_JoinThread(thread,nullptr); thread=LWP_THREAD_NULL; }
    wipe(&user,sizeof user);
}
}

// No LAN form. No account field may travel over HTTP.
static char typedEmail[200],typedPassword[200];
enum Screen { Choose, Keyboard, Code, Pc, Done };
enum : int { RowHere, RowCode, RowPc, RowCount };
static Screen screen=Choose;
static int row=0;
static const char* status="";
static bool statusBad=false;
// The on-screen keyboard: three layers, four rows of 12, then the action row.
static const char* const layers[3][4]={
    {"1234567890-_","qwertyuiop@.","asdfghjkl+!#","zxcvbnm,'?/$"},
    {"1234567890-_","QWERTYUIOP@.","ASDFGHJKL+!#","ZXCVBNM,'?/$"},
    {"`~!@#$%^&*()","[]{}<>\\|;:\"=","+-_/?.,'%#&*","0123456789^~"}};
enum Action { Shift,Symbols,Space,Delete,Field,Enter,Cancel,ActionCount };
static const char* const actionNames[ActionCount]={"Shift","#+=","Space","Delete","Email / Password","Sign in","Back"};
static const int actionWidth[ActionCount]={56,56,96,70,128,78,52};
static const char* const* shownActions=actionNames;
static int layer=0,keyRow=0,keyCol=0,fieldIndex=0;

static int pointerX=-1,pointerY=-1;
static int actionX(int i) { int x=40+(560-(56+56+96+70+128+78+52+6*4))/2; for(int j=0;j<i;++j) x+=actionWidth[j]+4; return x; }

static void drawChoose() {
    ui::centre(102,"Sign in to Brawl Online",250,true);
    ui::row(148,"On this Wii","Type with your Wii Remote, controller or USB keyboard",row==RowHere);
    ui::row(206,"With a code","Scan or enter it on your phone or PC",row==RowCode);
    ui::row(264,"From a PC","In the launcher: Skins, then Wii SD card",row==RowPc);
    if(screen==Pc) {
        ui::centre(336,"Sign in to Brawl Online on PC first.",248);
        ui::centre(364,"In the launcher: Skins, then Wii SD card.",228);
    } else ui::centre(350,"Online play needs your Brawl Online account.",205);
}
static void drawKeys() {
    for(int r=0;r<4;++r) for(int c=0;c<12;++c) {
        const bool focus=keyRow==r && keyCol==c;
        const int x=40+c*47,y=208+r*40;
        ui::rounded(x,y,43,36,focus?ui::Mint+22:ui::Panel+3);
        if(focus) ui::rounded(x+2,y+2,39,32,ui::Mint);
        char k[2]={layers[layer][r][c],0};
        ui::line(x+21-ui::widthOf(k,false)/2,y+3,k,focus?252:232,false,x+43);
    }
    for(int i=0;i<ActionCount;++i) {
        const bool focus=keyRow==4 && keyCol==i;
        const int x=actionX(i),y=370;
        const bool on=(i==Shift && layer==1) || (i==Symbols && layer==2);
        ui::rounded(x,y,actionWidth[i],36,focus?ui::Mint+22:on?ui::Mint+8:ui::Panel+3);
        if(focus) ui::rounded(x+2,y+2,actionWidth[i]-4,32,ui::Mint);
        ui::line(x+actionWidth[i]/2-ui::widthOf(shownActions[i],false)/2,y+3,shownActions[i],focus?252:228,false,x+actionWidth[i]);
    }
}
static void drawKeyboard() {
    ui::centre(94,"Sign in on this Wii",250,true);
    auto field=[&](int y,const char* label,const char* value,bool focus,bool secret) {
        ui::rounded(40,y,560,34,focus?ui::Mint+20:ui::Panel+4);
        if(focus) ui::rounded(42,y+2,556,30,ui::Mint);
        ui::line(54,y+2,label,focus?246:200,false,170);
        char shownText[64];
        const unsigned len=strlen(value);
        if(secret) { unsigned k=len<40?len:40; memset(shownText,'*',k); shownText[k]=0; }
        else snprintf(shownText,sizeof shownText,"%s",len>38?value+len-38:value);
        if(focus) strcat(shownText,"_");
        ui::line(176,y+2,shownText,252,false,590);
    };
    field(128,"Email",typedEmail,fieldIndex==0,false);
    field(166,"Password",typedPassword,fieldIndex==1,true);
    drawKeys();
    if(*status) ui::centre(410,status,statusBad?214:246);
}
// The code's digits: the big letters three times as large, smoothed.
static int bigWidth(const char* s) { return 3*ui::widthOf(s,true); }
static void bigLine(int x,int y,const char* s,int fg) {
    for(;*s;++s) {
        const auto* g=ui::font(*s,true)+1;
        const int w=g[-1]*3;
        for(int j=0;j<90;++j) for(int i=0;i<w;++i) {
            const int u=i>0?i-1:0,v=j>0?j-1:0;                 // thirds, from the middle of a source pixel
            const int c=u/3,r=v/3,fx=u%3,fy=v%3,c2=c<24?c+1:c,r2=r<29?r+1:r;
            const int top=g[r*25+c]*(3-fx)+g[r*25+c2]*fx,low=g[r2*25+c]*(3-fx)+g[r2*25+c2]*fx;
            const int alpha=(top*(3-fy)+low*fy)/9;
            if(!alpha || y+j>=480 || x+i>=640) continue;
            auto& p=ui::gray[y+j][x+i];
            p=p+((p&192)+fg/4-p)*alpha/255;
        }
        x+=w;
    }
}
static void drawCode() {
    ui::centre(98,"Sign in with a code",250,true);
    if(code::state==code::Failed) {
        ui::centre(210,code::failure,240);
        ui::centre(260,"Press A to try again.",246);
        return;
    }
    if(code::state!=code::Shown) { ui::centre(230,"Getting a code...",246); return; }
    // The QR code on white with the 4 blank modules around it that a phone needs.
    if(code::qrOk) {
        const int modules=code::qr.size+8,each=246/modules,side=modules*each,x0=52,y0=144;
        ui::box(x0,y0,side,side,ui::Paper+63);
        for(int y=0;y<code::qr.size;++y) for(int x=0;x<code::qr.size;++x)
            if(code::qr.dark[y][x]) ui::box(x0+(x+4)*each,y0+(y+4)*each,each,each,ui::Paper);
    }
    auto right=[](int y,const char* s,int fg,bool big=false) { ui::line(450-ui::widthOf(s,big)/2,y,s,fg,big,606); };
    right(150,"Scan this with your phone, or open",228);
#ifdef BENCH
    right(182,BENCH_SITE "/wii/signin",252);
#else
    right(182,"brawlonline.net/wii/signin",252);
#endif
    right(214,"and enter:",228);
    char shown[8];
    snprintf(shown,sizeof shown,"%.3s %.3s",code::digits,code::digits+3);
    bigLine(450-bigWidth(shown)/2,244,shown,252);
    right(348,"This Wii then signs in by itself.",205);
}
static void drawDone() {
    ui::centre(150,"Signed in",252,true);
    ui::centre(210,who,240,true);
    ui::centre(280,"This Wii now plays online with your account.",230);
    ui::centre(320,"Press A to continue.",246);
}
static void drawPage() {
    if(screen==Keyboard) drawKeyboard();
    else if(screen==Code) drawCode();
    else if(screen==Done) drawDone();
    else drawChoose();
}
static void show(const char* footer) {
    ui::pageFn=drawPage;
    ui::controls=footer;
    ui::draw("",true);
    ui::pageFn=nullptr;
    ui::controls=nullptr;
}
static void showProgress(const char* text) {
    status=text; statusBad=false;
    show("Please wait. Keep the Wii on.");
}
static const char* footerFor() {
    return screen==Keyboard?"A Type   B Delete   +/START Sign in   HOME Back":
           screen==Done?"A   Continue":
           screen==Code?(code::state==code::Failed?"A   Try again       B   Back":"B   Back"):
           "Up / Down   Move       A   Select       B   Back";
}
static void moveKey(int dx,int dy) {
    if(dy) {
        const int before=keyRow;
        keyRow=(keyRow+dy+5)%5;
        if(keyRow==4 && before!=4) keyCol=keyCol*ActionCount/12;
        else if(before==4 && keyRow!=4) keyCol=(actionX(keyCol)+actionWidth[keyCol]/2-40)/47;
        if(keyCol>11) keyCol=11;
    }
    if(dx) keyCol=(keyCol+dx+(keyRow==4?ActionCount:12))%(keyRow==4?ActionCount:12);
}
static bool keyAt(int x,int y,int& r,int& c) {
    for(int i=0;i<ActionCount;++i) if(x>=actionX(i) && x<actionX(i)+actionWidth[i] && y>=370 && y<406) { r=4; c=i; return true; }
    if(x<40 || x>=40+12*47 || y<208 || y>=208+4*40) return false;
    r=(y-208)/40; c=(x-40)/47;
    return true;
}
static char* otherText=nullptr;                   // another page's text (report.h), else the field of the sign-in
static unsigned otherSize=0;
static char* typed() { return otherText?otherText:fieldIndex?typedPassword:typedEmail; }
static unsigned typedSize() { return otherText?otherSize:sizeof typedEmail; }
static void typeChar(char ch) {
    char* t=typed();
    const unsigned n=strlen(t);
    if(n+1<typedSize()) { t[n]=ch; t[n+1]=0; }
    if(layer==1) layer=0;   // one capital, as phone keyboards
}
static void backspace() { char* t=typed(); unsigned n=strlen(t); if(n) t[n-1]=0; }
static void clearTyped() { wipe(typedEmail,sizeof typedEmail); wipe(typedPassword,sizeof typedPassword); }
static bool submitTyped() {
    if(!typedEmail[0] || !typedPassword[0]) { status="Enter your email and password."; statusBad=true; return false; }
    progress=showProgress;
    char email[200];
    snprintf(email,sizeof email,"%s",typedEmail);
    const bool ok=signIn(email,typedPassword);   // wipes the password
    wipe(typedPassword,sizeof typedPassword);
    progress=nullptr;
    status=message; statusBad=!ok;
    if(ok) { clearTyped(); screen=Done; }
    else fieldIndex=1;
    return ok;
}
static bool keyboardReady=false;
static void startKeys() {
    layer=0; keyRow=1; keyCol=0;
    if(!keyboardReady && !bo_gca_open()) keyboardReady=KEYBOARD_Init(nullptr)>=0;   // a USB keyboard works too; it stays for the session
    WPAD_SetDataFormat(WPAD_CHAN_0,WPAD_FMT_BTNS_ACC_IR);
    WPAD_SetVRes(WPAD_CHAN_0,640,480);
}
static void enterKeyboard() {
    screen=Keyboard; fieldIndex=typedEmail[0]?1:0;
    status=drive?"Brawl Online account email and password.":"Check Project+ on the USB or SD first."; statusBad=!drive;
    startKeys();
}
static void leaveKeyboard() {
    clearTyped();
    WPAD_SetDataFormat(WPAD_CHAN_0,WPAD_FMT_BTNS);
}
// The on-screen keyboard's buttons, the pointer and a USB keyboard, typing into typed(). What they mean for the page is its own.
enum Keyed { Nothing, Moved, OtherField, Entered, Submitted, Left };   // Entered: a USB keyboard's Enter
static Keyed keys(unsigned w,unsigned p) {
    Keyed did=Nothing;
    if(keyboardReady) {
        keyboard_event ev;
        while(did<OtherField && KEYBOARD_GetEvent(&ev)>0) {
            if(ev.type!=KEYBOARD_PRESSED) continue;
            const unsigned s=ev.symbol;
            did=Moved;
            if(s>=32 && s<127) { char* t=typed(); unsigned n=strlen(t); if(n+1<typedSize()) { t[n]=char(s); t[n+1]=0; } }
            else if(s==KS_BackSpace) backspace();
            else if(s==KS_Tab) did=OtherField;
            else if(s==KS_Return || s==KS_KP_Enter) did=Entered;
            else if(s==KS_Escape) did=Left;
        }
        wipe(&ev,sizeof ev);
        if(did>=OtherField) return did;
    }
    // The Wii Remote's pointer picks the key under it; the D-pad and the GameCube controller move from key to key.
    ir_t ir={};   // (without a Wii Remote nothing is written to it)
    WPAD_IR(WPAD_CHAN_0,&ir);
    if(ir.valid) {
        int r,c;
        const int x=int(ir.x),y=int(ir.y);
        if((x!=pointerX || y!=pointerY) && keyAt(x,y,r,c) && (r!=keyRow || c!=keyCol)) { keyRow=r; keyCol=c; did=Moved; }
        pointerX=x; pointerY=y;
    }
    static int stickWait;
    const int sx=PAD_StickX(0),sy=PAD_StickY(0);
    if(stickWait) --stickWait;
    int dx=((w&WPAD_BUTTON_RIGHT) || (p&PAD_BUTTON_RIGHT))-((w&WPAD_BUTTON_LEFT) || (p&PAD_BUTTON_LEFT));
    int dy=((w&WPAD_BUTTON_DOWN) || (p&PAD_BUTTON_DOWN))-((w&WPAD_BUTTON_UP) || (p&PAD_BUTTON_UP));
    if(!dx && !dy && !stickWait && (sx>50 || sx<-50 || sy>50 || sy<-50)) {
        dx=sx>50?1:sx<-50?-1:0; dy=sy<-50?1:sy>50?-1:0; stickWait=10;
    }
    if(dx || dy) { moveKey(dx,dy); did=Moved; }
    if((w&WPAD_BUTTON_B) || (p&PAD_BUTTON_B)) { backspace(); did=Moved; }
    if((w&WPAD_BUTTON_MINUS) || (p&PAD_BUTTON_X)) { layer=layer==1?0:1; did=Moved; }
    // Its own A alone: a GameCube controller's, with a Wii Remote lying around, typed nothing and changed the field.
    if(!otherText && (w&WPAD_BUTTON_A) && ir.valid && ir.x>=40 && ir.x<600 && ir.y>=128 && ir.y<202) {
        fieldIndex=ir.y<165?0:1;
        return Moved;
    }
    if((w&WPAD_BUTTON_1) || (p&PAD_BUTTON_Y)) return otherText?Moved:OtherField;
    if((w&WPAD_BUTTON_PLUS) || (p&PAD_BUTTON_START)) return Submitted;
    if((w&WPAD_BUTTON_A) || (p&PAD_BUTTON_A)) {
        did=Moved;
        if(keyRow<4) typeChar(layers[layer][keyRow][keyCol]);
        else switch(keyCol) {
            case Shift: layer=layer==1?0:1; break;
            case Symbols: layer=layer==2?0:2; break;
            case Space: typeChar(' '); break;
            case Delete: backspace(); break;
            case Field: return OtherField;
            case Enter: return Submitted;
            case Cancel: return Left;
        }
    }
    return did;
}
// The same keyboard for another page: its words for the last row, its text.
static void openKeys(const char* const* names,char* text,unsigned size) { shownActions=names; otherText=text; otherSize=size; startKeys(); }
static void closeKeys() { shownActions=actionNames; otherText=nullptr; WPAD_SetDataFormat(WPAD_CHAN_0,WPAD_FMT_BTNS); }
// Options > Account when signed in: sign out (switch accounts by signing in again).
static bool confirmSignOut() {
    static bool asking;
    asking=true;
    auto page=[]() {
        ui::centre(120,"Account",250,true);
        ui::centre(180,linked?who:"",240,true);
        if(asking) {
            ui::centre(250,"Sign out of Brawl Online on this Wii?",240);
            ui::centre(282,"You can sign in again, or with another account, at any time.",210);
        } else ui::centre(266,message,240);
    };
    bool out=false;
    for(bool redraw=true;;) {
        if(redraw) { ui::pageFn=page; ui::controls=asking?"A   Sign out       B   Cancel":"A   Continue"; ui::draw("",true); ui::pageFn=nullptr; ui::controls=nullptr; redraw=false; }
        ui::refreshBadge();
        VIDEO_WaitVSync();
        WPAD_ScanPads(); PAD_ScanPads();
        const unsigned w=WPAD_ButtonsDown(0),p=PAD_ButtonsDown(0);
        const bool a=(w&WPAD_BUTTON_A) || (p&PAD_BUTTON_A),b=(w&(WPAD_BUTTON_B|WPAD_BUTTON_HOME)) || (p&(PAD_BUTTON_B|PAD_BUTTON_START));
        if(!asking) { if(a || b) break; continue; }
        if(b) break;
        if(a) {
            out=signOut();
            snprintf(message,sizeof message,"%s",out?"Signed out. Sign in again from the home screen.":"Could not sign out. Check the USB or SD.");
            if(out) { linked=false; who[0]=0; }
            asking=false; redraw=true;
        }
    }
    return out;
}
// The whole sign-in, from the home screen, Options or the game's request. True: an account is now linked.
static bool run(Screen first=Choose) {
    screen=first; row=0; status=""; statusBad=false;
    bool redraw=true,ok=false;
    if(first==Keyboard) enterKeyboard();
    int codeState=-1;                  // what the code's screen shows; -1: nothing asked yet
    // A press that opened a screen is not also a press on it: inputs wait a moment after every change of screen.
    unsigned quiet=12;
    unsigned lastW=WPAD_ButtonsHeld(0),lastP=PAD_ButtonsHeld(0);
    Screen seen=screen;
    for(;;) {
        if(redraw) { show(footerFor()); redraw=false; }
        ui::refreshBadge();
        VIDEO_WaitVSync();
        WPAD_ScanPads(); PAD_ScanPads();
        // Sample releases even during a screen transition. Holding a key
        // through a redraw must not type another character or delete twice.
        const unsigned wh=WPAD_ButtonsHeld(0),ph=PAD_ButtonsHeld(0);
        const unsigned w=wh&~lastW,p=ph&~lastP;
        lastW=wh; lastP=ph;
        if(screen!=seen) { seen=screen; quiet=12; }
        if(screen==Code) {
            if(codeState<0) { code::begin(); codeState=code::state; redraw=true; continue; }
            const int s=code::state;
            if(s!=codeState) { codeState=s; redraw=true; }
            if(s==code::Got) {
                progress=showProgress;
                const bool kept=keep(code::user,code::game);
                progress=nullptr;
                code::end(); codeState=-1;
                if(kept) { screen=Done; status=""; }
                else { snprintf(code::failure,sizeof code::failure,"%s",message); code::fail(); codeState=code::Failed; }
                redraw=true;
                continue;
            }
        }
        if(quiet) { --quiet; continue; }
        const bool back=(w&(WPAD_BUTTON_B|WPAD_BUTTON_HOME)) || (p&PAD_BUTTON_B);
        const bool accept=(w&WPAD_BUTTON_A) || (p&PAD_BUTTON_A);
        const bool up=(w&WPAD_BUTTON_UP) || (p&PAD_BUTTON_UP),down=(w&WPAD_BUTTON_DOWN) || (p&PAD_BUTTON_DOWN);
        if(screen==Done) {
            if(accept || back || (p&PAD_BUTTON_START) || (w&WPAD_BUTTON_PLUS)) { ok=true; break; }
            continue;
        }
        if(screen==Choose || screen==Pc) {
            if(screen==Pc && back) { screen=Choose; redraw=true; continue; }
            if(back || (p&PAD_BUTTON_START)) break;
            if(up!=down) { row=(row+(down?1:RowCount-1))%RowCount; screen=Choose; redraw=true; }
            else if(accept) {
                if(row==RowHere) enterKeyboard();
                else if(row==RowCode) screen=Code;
                else screen=Pc;
                redraw=true;
            }
            continue;
        }
        if(screen==Code) {
            if(back || (accept && codeState==code::Failed)) {
                showProgress("");              // the page itself, while the last request ends
                code::end(); codeState=-1; redraw=true;
                if(back) screen=Choose;
            }
            continue;
        }
        // Keyboard
        if(w&WPAD_BUTTON_HOME) { leaveKeyboard(); screen=Choose; status=""; redraw=true; continue; }
        const Keyed did=keys(w,p);
        if(did==Nothing) continue;
        redraw=true;
        if(did==Left) { leaveKeyboard(); screen=Choose; status=""; }
        else if(did==OtherField || (did==Entered && fieldIndex==0)) fieldIndex^=1;
        else if(did==Submitted && fieldIndex==0 && !typedPassword[0] && typedEmail[0]) fieldIndex=1;
        else if(did==Entered || did==Submitted) { show(footerFor()); submitTyped(); }
    }
    if(screen==Keyboard || keyboardReady) leaveKeyboard();
    screen=Choose;
    return ok;
}
}
