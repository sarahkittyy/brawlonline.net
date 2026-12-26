#pragma once
// The private-server builds keep every frame's checksum (rb_check.cpp) for the test bench, which
// compares it with the PC client's own list (pair64o/auditlib.py). Not in a release.
namespace wii {
struct AuditRow { unsigned frame,checksum,rng[3],fighters; };
void auditSum(unsigned frame,unsigned checksum);   // the same from rollback, once the frame is confirmed: the checksum only
void auditFrame(unsigned frame);              // the state the frame starts from
}
