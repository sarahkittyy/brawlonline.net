#ifdef WII_LOCAL
#include "wii/frame_audit.h"
#include "wii/rb_check.h"
// Read by the test bench through the symbols (pair64o/auditlib.py).
enum { AuditRows=270 };                       // 4.5 s at 60 fps. The bench collects every 2 s and fails on any gap.
extern "C" { wii::AuditRow boAudit[AuditRows]; unsigned boAuditCount,boAuditMatch; }
namespace wii {
void auditSum(unsigned frame,unsigned checksum) {
    if(!frame) { boAuditCount=0; ++boAuditMatch; }
    boAudit[frame%AuditRows]={frame,checksum,{0,0,0},0};
    __atomic_store_n(&boAuditCount,frame+1,__ATOMIC_RELEASE);
}
void auditFrame(unsigned frame) {
    if(!frame) { boAuditCount=0; ++boAuditMatch; }
    rb::Fields f;
    AuditRow& r=boAudit[frame%AuditRows];
    r.checksum=rb::checksum(&f);
    r.frame=frame; r.fighters=f.fighters;
    for(unsigned i=0;i<3;++i) r.rng[i]=f.rng[i];
    __atomic_store_n(&boAuditCount,frame+1,__ATOMIC_RELEASE);
}
}
#endif
