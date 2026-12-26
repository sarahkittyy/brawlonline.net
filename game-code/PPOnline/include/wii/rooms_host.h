#pragma once
#include "wii/rooms_api.h"
// The plugin's objects as the block's sources name them. Include last.
namespace wii { namespace roomsCode { extern const Host* host; } }
namespace PPOM { inline Block& hostBlock() { return *wii::roomsCode::host->block; } }
#define menu (*::wii::roomsCode::host->menu)
#define room (*::wii::roomsCode::host->room)
#define g_block hostBlock()
