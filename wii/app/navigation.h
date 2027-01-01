#pragma once
namespace ui {
// Before Summary: the home screen's rows. Bug is Options' Report, on the home screen too.
enum PageId { Play, SignIn, Sources, More, Bug, Summary, Retry, SdTest, UsbTest, LessLag, SaveReplays, ShowPing, Report, Account, Exit, PageCount };
struct Navigation {
    int focus=Play;
    bool enabled[PageCount]={};
    bool visible=false,advanced=false;
    bool selectable(int id) const {
        return id>=0 && id<PageCount && enabled[id] && (id>=Summary)==advanced;
    }
    void move(int direction) {
        for(int i=0;i<PageCount;i++) {
            focus=(focus+direction+PageCount)%PageCount;
            if(selectable(focus)) return;
        }
        advanced=false;
        focus=More;
    }
    int home() const { return enabled[Play]?Play:enabled[Sources]?Sources:More; }
    void openOptions() { advanced=true; focus=More; move(1); }
    void back() { focus=advanced?More:home(); advanced=false; }
};
}
