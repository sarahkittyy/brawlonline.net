#pragma once
// The time a certificate is checked against. A Wii's own clock is often wrong (a flat battery, never set): the server's
// certificate is then "not valid yet" or "expired", and the console got no updates, no sign-in and no bug report out
// (Discord, 2027-01-01). So when a connection fails on the date, and only then, the app asks the server for the time over
// plain HTTP and tries once more. The console's own date stays as it is.
// Anyone on the way can answer that question, so all it decides is whether a certificate is out of date: who signed it and
// for which name is checked as ever, and a time from before this file was written is refused.
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
namespace rightTime {
constexpr int64_t Oldest=1798761600;             // 2027-01-01
static volatile int ahead=0;                     // seconds from the console's clock to the server's, in this run
static int64_t now() { return int64_t(time(nullptr))+ahead; }
// As br_x509_minimal_set_time takes it: days since the year 0, and seconds.
static void parts(int64_t t,uint32_t& days,uint32_t& seconds) {
    if(t<0) t=0;
    days=uint32_t(719528+t/86400); seconds=uint32_t(t%86400);
}
// "Date: Fri, 01 Jan 2027 07:20:22 GMT" among an answer's headers, in seconds since 1970. 0: none, or not a time.
static int64_t fromHeaders(const char* text) {
    static const char months[]="JanFebMarAprMayJunJulAugSepOctNovDec";
    for(const char* p=text;(p=strstr(p,"\r\n"));) {
        p+=2;
        if(!strncmp(p,"\r\n",2)) return 0;       // the headers' end
        if(strncasecmp(p,"date:",5)) continue;
        int day,year,hour,minute,second,length=0; char month[4]={};
        if(sscanf(p+5," %*3[A-Za-z], %2d %3[A-Za-z] %4d %2d:%2d:%2d GMT%n",&day,month,&year,&hour,&minute,&second,&length)!=6 || !length) return 0;
        const char* const at=strlen(month)==3?strstr(months,month):nullptr;
        if(!at || (at-months)%3 || day<1 || day>31 || year<1970 || year>2099 || hour<0 || hour>23 || minute<0 || minute>59 ||
           second<0 || second>60) return 0;
        // Days since 1970, with years that begin in March.
        const int m=int(at-months)/3+1,y=m<3?year-1:year;
        const int days=365*y+y/4-y/100+y/400+(153*(m<3?m+9:m-3)+2)/5+day-1-719468;
        return int64_t(days)*86400+hour*3600+minute*60+second;
    }
    return 0;
}
static bool set(int64_t server) {
    const int64_t by=server-int64_t(time(nullptr));
    if(server<Oldest || by>INT32_MAX || by<INT32_MIN) return false;
    ahead=int(by);
    return true;
}
}
