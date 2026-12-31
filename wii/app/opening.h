#pragma once
#include <math.h>
#include <ogc/conf.h>
// Three GX textures, one after the other: the sky (512x512, RGB565), the ball (196x196) and the title (656x160),
// both RGB5A3. Drawn by Hero88go and Seimy for the port's Wii Menu channel.
asm(".pushsection .rodata\n.balign 32\nboBanner:\n.incbin \"../art/opening.bin\"\n.popsection");
extern "C" const unsigned short boBanner[];
namespace opening {
static unsigned tex(unsigned offset,int w,int x,int y) {
    return boBanner[offset/2+(y&~3)*w+(x&~3)*4+(y&3)*4+(x&3)];
}
static unsigned rgb(unsigned c,bool sky) {
    return ((c>>(sky?11:10)&31)<<19)|((c>>5&(sky?63:31))<<(sky?10:11))|((c&31)<<3);
}
// The sky was drawn teal and blue: its light in the menu's green, the dark parts darker, the stars still white.
static unsigned green(unsigned c) {
    const int r=c>>16,g=(c>>8)&255,b=c&255;
    const int white=r<g?(r<b?r:b):(g<b?g:b),v=(r+g+b)/3-white,light=v*v/120;
    const int base=white*3/4;
    return unsigned(base+light/8)<<16|unsigned(base+light*9/8)<<8|unsigned(base+light/4);
}
static void pane(unsigned* row,int y,int width,int height,int center,int offset,int w,int h) {
    int v=y-center+height/2;
    if(v<0 || v>=height) return;
    int sy=v*h/height;
    for(int x=0;x<width;x++) {
        unsigned c=tex(offset,w,x*w/width,sy);
        unsigned &dst=row[(640-width)/2+x];
        if(c&32768) dst=rgb(c,false);
        else if(c>=4096) {
            unsigned a=c>>12, b=8-a;
            unsigned src=((c&3840)<<12)|((c&240)<<8)|((c&15)<<4);
            dst=((((src&0xff00ff)*a+(dst&0xff00ff)*b)>>3)&0xff00ff) |
                ((((src&0xff00)*a+(dst&0xff00)*b)>>3)&0xff00);
        }
    }
}
static ui::Yuv convert(unsigned c) {return ui::color(c>>16,(c>>8)&255,c&255);}
static void render(unsigned *fb,int height,float t) {
    const bool wide=CONF_GetAspectRatio()==CONF_ASPECT_16_9;
    const float angle=t*0.523598776f;
    const int dx=int(cosf(angle)*65536*.61f),dy=int(sinf(angle)*65536*.61f);
    const int orb=166+int(13*sinf(3.14159f*t)*sinf(3.14159f*t));
    const int title=504+int(12*sinf(2.1f*t)*sinf(2.1f*t));
    for(int line=0;line<height;line++) {
        unsigned row[640];
        int y=wide?60+line*360/height:line*480/height;
        int u=(256<<16)-320*dx+(y-240)*dy;
        int v=(256<<16)+320*dy+(y-240)*dx;
        for(int x=0;x<640;x++,u+=dx,v-=dy)
            row[x]=green(rgb(tex(0,512,u>>16,v>>16),true));
        pane(row,y,orb,orb,160,524288,196,196);
        pane(row,y,title,title*160/656,304,601120,656,160);
        for(int x=0;x<640;x+=2) {
            auto a=convert(row[x]),b=convert(row[x+1]);
            *fb++=(unsigned(a.y)<<24)|(((a.u+b.u+1)/2)<<16)|(unsigned(b.y)<<8)|((a.v+b.v+1)/2);
        }
    }
}
// While the start's work goes on behind it: a second at least, 3.2 at most. Any button on a GameCube controller ends it.
template<class F> static void play(GXRModeObj *mode,void *fb,F done) {
    if(mode->fbWidth!=640 || !mode->xfbHeight || mode->xfbHeight>576) return;
    unsigned *back=(unsigned*)memalign(32,640*mode->xfbHeight*2);
    if(!back) return;
    unsigned *front=(unsigned*)fb;
    u64 start=gettime();
    for(;;) {
        unsigned ms=ticks_to_millisecs(gettime()-start);
        if(ms>=3200 || (ms>=1000 && done())) break;
        PAD_ScanPads();
        if(PAD_ButtonsDown(0)) break;
        render(back,mode->xfbHeight,ms*.001f);
        DCFlushRange(back,640*mode->xfbHeight*2);
        VIDEO_SetNextFramebuffer(MEM_K0_TO_K1(back));
        VIDEO_Flush();
        VIDEO_WaitVSync();
        auto temp=front; front=back; back=temp;
    }
    ui::show("Starting Brawl Online for Wii...");
    VIDEO_SetNextFramebuffer(MEM_K0_TO_K1(fb));
    VIDEO_Flush(); VIDEO_WaitVSync(); VIDEO_WaitVSync();
    free(front==fb?back:front);
}
}
