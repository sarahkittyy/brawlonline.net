#pragma once

class CoreApi;

// A fighter goes into its Final Smash only while it has one (final_smash.cpp).
namespace FinalSmash {
    void install(CoreApi* api);
}
