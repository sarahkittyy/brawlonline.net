#pragma once
namespace wii { namespace rb {
struct Fields { unsigned game,rng[3],fighters,port[4][6]; };
unsigned checksum(Fields* out=nullptr);
} }
