// Gecko Codes > Disable Screen Shake (docs/game-code.md, Gecko Codes).
//
// A quake (cmReqQuake) gives the gfCamera an offset at +0x9C (three floats, set every frame by the
// camera controller), and gfCamera::calc moves the view matrix by it. That view matrix is match
// state (a screen KO places the fighter from it), so it keeps the shake on every machine.
//
// The picture is drawn with the scene root's g3d cameras, which it sets once a frame through
// gfCamera::toG3D: that runs calc on a copy of the gfCamera and never writes the gfCamera. Around
// those two calls the offset is zeroed and put back. toG3D's other callers (camera controllers)
// read their g3d camera back into a gfCamera, so they are told apart by the return address.
#include "variant.h"
#if PPON_LAUNCHER_LOOKS
#include "screen_shake.h"
#include "ppom.h"

namespace ScreenShake {

    static const u32 CAMERA_QUAKE = 0x9C;
    // fn_8000DBA8's calls: the scene camera (gfCameraManager +0) and the HUD layer's (+0x604).
    static const u32 SCENE_CALL = 0x8000DCD8, LAYER_CALL = 0x8000DDA8;

    typedef void (*ToG3DFn)(void* camera, void* g3dCamera);
    static ToG3DFn s_origToG3D;

    static void hkToG3D(void* camera, void* g3dCamera)
    {
        const u32 lr = (u32)__builtin_return_address(0);
        if (!(PPOM::g_block.local.codes & PPOM::CODE_NO_SCREEN_SHAKE) || (lr != SCENE_CALL && lr != LAYER_CALL)) {
            s_origToG3D(camera, g3dCamera);
            return;
        }
        float* quake = (float*)((u8*)camera + CAMERA_QUAKE);
        const float saved[3] = {quake[0], quake[1], quake[2]};
        quake[0] = quake[1] = quake[2] = 0.0f;
        s_origToG3D(camera, g3dCamera);
        for (int i = 0; i < 3; i++) quake[i] = saved[i];
    }

    void install(CoreApi* api)
    {
        api->syReplaceFunc(0x80018EC4, reinterpret_cast<void*>(hkToG3D), (void**)&s_origToG3D);
    }
}
#endif
