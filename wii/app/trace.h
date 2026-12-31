#pragma once
// How long each step of the start took: start.txt in the app's folder, milliseconds since the app began. A console's
// SD slot and network can't be measured anywhere else.
namespace trace {
static u64 began;
static char text[1024];
static int used=0;
static unsigned now() { return unsigned(ticks_to_millisecs(gettime()-began)); }
static void mark(const char* what,unsigned at=now()) {
    if(used<int(sizeof text)-80) used+=snprintf(text+used,80,"%6u  %s\n",at,what);
}
static void save() { writeExact("start.txt",(const Byte*)text,used); }
}
