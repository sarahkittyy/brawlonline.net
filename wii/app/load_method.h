#pragma once
#include <cstdio>
#include <cstring>
#include <strings.h>

namespace loadmethod {
enum Mode { Unknown, Auto, USB, Disc };
static const char* heading="Project+   /   Wii";

// Read only the simple elements used by Project+ 3.2.1. Reject unsupported
// syntax instead of guessing a setting from a comment or Dolphin section.
static Mode parse(const char* p) {
    // TinyXML2 accepts a UTF-8 BOM written by desktop editors.
    if(!strncmp(p,"\xef\xbb\xbf",3)) p+=3;
    char stack[16][48];
    unsigned depth=0;
    bool root=false,launcher=false,config=false,global=false,wii=false;
    Mode common=Auto,overrideMode=Unknown;
    bool seen[2]={};
    while(*p) {
        if(!strncmp(p,"<!--",4)) {
            p=strstr(p+4,"-->");
            if(!p) return Unknown;
            p+=3;
            continue;
        }
        if(!root && !strncmp(p,"<?xml ",6)) {
            p=strstr(p+6,"?>");
            if(!p) return Unknown;
            p+=2;
            continue;
        }
        if(*p!='<') {
            if(!depth && !strchr(" \r\n\t",*p)) return Unknown;
            ++p;
            continue;
        }
        ++p;
        bool close=*p=='/';
        if(close) ++p;
        size_t n=strspn(p,"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-.");
        if(!n || n>=sizeof stack[0]) return Unknown;
        char tag[48]={};
        memcpy(tag,p,n);
        p+=n;
        p+=strspn(p," \r\n\t");
        bool empty=*p=='/';
        if(empty) ++p;
        if(*p++!='>') return Unknown;
        if(close) {
            if(empty || !depth || strcmp(stack[--depth],tag)) return Unknown;
            continue;
        }
        if(depth==16) return Unknown;
        bool* section=nullptr;
        if(!depth) {
            if(strcmp(tag,"root")) return Unknown;
            section=&root;
        } else if(!strcmp(tag,"launcher") && depth==1) section=&launcher;
        else if(depth==2 && !strcmp(stack[1],"launcher") && !strcmp(tag,"config")) section=&config;
        else if(depth>=3 && !strcmp(stack[1],"launcher") && !strcmp(stack[2],"config")) {
            if(depth==3 && !strcmp(tag,"global")) section=&global;
            if(depth==3 && !strcmp(tag,"wii")) section=&wii;
            if(depth==4 && !strcmp(tag,"loadMethod") &&
               (!strcmp(stack[3],"global") || !strcmp(stack[3],"wii"))) {
                int slot=!strcmp(stack[3],"wii");
                if(empty || seen[slot]) return Unknown;
                seen[slot]=true;
                Mode& target=slot?overrideMode:common;
                if(!strncasecmp(p,"auto</loadMethod>",17)) target=Auto;
                else if(!strncasecmp(p,"disc</loadMethod>",17)) target=Disc;
                else if(!strncasecmp(p,"usb</loadMethod>",16)) target=USB;
                else return Unknown;
            }
        }
        if(section) {
            if(*section) return Unknown;
            *section=true;
        }
        if(!empty) strcpy(stack[depth++],tag);
    }
    if(depth || !config || (!global && !wii)) return Unknown;
    return seen[1]?overrideMode:common;
}

inline bool suggestUsb(Mode mode,unsigned copies,unsigned sized,bool partial,bool anyName) {
    return mode==Auto && copies==1 && sized==1 && !partial && !anyName;
}

inline const char* guidance(Mode mode,unsigned copies,unsigned sized,bool partial,
                            bool named,bool anyName=false,bool unavailable=false) {
    if(mode==Unknown) return "Check Settings > Load Method.";
    if(mode==Disc) return "Disc selected. USB not selected.";
    if(unavailable) return mode==USB?"Check USB connection, then retry.":"No USB access. Check disc or drive.";
    if(partial) return "USB scan incomplete. Check drive.";
    if(!copies) return mode==USB?"USB selected. No US image found.":"Auto. No US image found on USB.";
    if(copies>1) return "Multiple images. Check selection.";
    if(!sized) return "Check image size and split parts.";
    if(mode==USB) return "USB selected. Auto filter unused.";
    if(!named && anyName) return "Auto matched another USB entry.";
    return named?"Auto name matches. Boot untested.":"Auto may miss USB. Try USB mode.";
}

static Mode scan(const char* path="sd:/Project+/launcher/config.xml") {
    static char xml[16385];
    Mode m=Unknown;
    FILE* f=fopen(path,"rb");
    if(f) {
        size_t n=fread(xml,1,sizeof xml,f);
        if(n<sizeof xml && feof(f) && !ferror(f) && !memchr(xml,0,n)) {
            xml[n]=0;
            m=parse(xml);
        }
        fclose(f);
    }
    heading=m==Auto?"Load Method: Auto":m==USB?"Load Method: USB":
            m==Disc?"Load Method: Disc":"Load Method: Unknown";
    return m;
}
}
