#pragma once
// Memory of the room screen's pictures, 32-byte aligned, beside the room block (rooms_load.cpp). Null without the block.
namespace wii { namespace roomsCode { enum : unsigned { Pictures=4480 }; extern unsigned char* pictures; } }
