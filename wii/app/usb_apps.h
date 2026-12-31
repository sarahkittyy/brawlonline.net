#pragma once
#include <cstdio>
#include <cstring>
#include <dirent.h>
#include <sys/stat.h>
#include <cerrno>
#include <initializer_list>
namespace usbapps {
// On-demand, read-only Homebrew listing. Never use a display name as a launch path.
struct List {
    char names[96][35]={};
    unsigned count=0,index=0;
    bool partial=false,opened=false;
    char status[72]={};
    void scan(const char *apps) {
        count=index=0;
        partial=false;
        DIR *dir=opendir(apps);
        opened=dir!=nullptr;
        if(!dir) return;
        for(unsigned step=0;;++step) {
            errno=0;
            dirent *e=readdir(dir);
            if(!e) { if(errno) partial=true;break; }
            if(step>=512) {partial=true;break;}
            const char *name=e->d_name;
            if(name[0]=='.' || strpbrk(name,"/:\\")) continue;
            for(const char *ext:{"dol","elf"}) {
                char path[384];
                int n=snprintf(path,sizeof path,"%s/%s/boot.%s",apps,name,ext);
                if(n<0 || size_t(n)>=sizeof path) { partial=true; break; }
                struct stat st;
                if(stat(path,&st)) {
                    if(errno!=ENOENT && errno!=ENOTDIR) partial=true;
                    continue;
                }
                if(!S_ISREG(st.st_mode) || st.st_size<4) continue;
                FILE *f=fopen(path,"rb");
                if(!f) {partial=true;continue;}
                unsigned char h[4];
                bool ok=fread(h,1,sizeof h,f)==sizeof h;
                fclose(f);
                if(!ok) {partial=true;continue;}
                if(count==96) {partial=true;break;}
                char *p=names[count++];
                snprintf(p,sizeof names[0],"%.25s/boot.%s",name,ext);
                for(;*p;++p) if((unsigned char)*p<32 || (unsigned char)*p>126) *p='?';
                break;
            }
            if(count==96 && partial) break;
        }
        closedir(dir);
    }
    const char *show(int step) {
        if(!opened) return "USB /apps unavailable";
        if(!count) return partial?"USB apps scan incomplete":"No USB Homebrew apps found";
        if(step) index=(index+count+step)%count;
        snprintf(status,sizeof status,"USB %u/%u%s  %s",index+1,count,partial?"*":"",names[index]);
        return status;
    }
};
}
