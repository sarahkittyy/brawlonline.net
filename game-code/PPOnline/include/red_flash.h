#pragma once

class CoreApi;

// Gecko Codes > Red Flash on L-Cancel Failure (LOCAL.codes, CODE_RED_FLASH_L_CANCEL): this player's
// fighter flashes red when P+ counts a missed L-cancel (red_flash.cpp).
namespace RedFlash {
    void install(CoreApi* api);
}
