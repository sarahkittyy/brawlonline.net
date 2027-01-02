// Any screen shape (docs/game-code.md, Any screen shape): LOCAL.aspect (Dolphin, every frame) is the
// shape this machine shows the picture at, and the game draws for it. A screen wider than the
// cameras' 16:9 (21:9) shows more of the stage at the sides, a narrower one (4:3, 16:10) more above
// and below; the 16:9 picture every machine would draw is the middle of it, with the HUD in it, and
// nothing is stretched.
//
// Only the last step of drawing changes: the projection a camera hands to the graphics chip.
// Brawl's cameras (gfCameraManager's, the camera controllers, the scene roots' g3d cameras) are
// the match's state: the camera frames the fighters with its aspect, and a screen KO places the
// fighter from the camera, which is why every machine plays with the same 16:9 ones
// (PinScreenSetting, OnlineMatch::setupMatch). They are not touched, nor read differently: the
// two functions that send a camera's projection to GX (GXSetProjection keeps its six numbers in
// the GX state, drawn with at the next primitive) run as they are, and the numbers are then scaled
// there: x by 1/ratio on a wider screen, y by ratio on a narrower one. The 3D scene, the HUD's
// models, the name tags over the fighters, the pause screen and the menus are all drawn in
// perspective through those two, so they come out in place with one rule; the bubble of a fighter
// off the 16:9 picture sits at that picture's edge, where the match's camera puts it.
//
// A texture projected from a camera has to move with it. A g3d projection map (a material whose
// texture is mapped from the camera, as Fountain of Dreams' water samples a copy of the screen for
// its reflection: bug report #521) takes its texture matrix from the camera's own numbers
// (Camera::GetProjectionTexMtx), not from the GX state, so it was still framed for 16:9 while the
// picture it reads was drawn for the screen. Its rows are scaled the same way as the projection's.
//
// One thing does not belong in the middle: the HUD's own edges. On a narrower screen the 16:9
// picture is a band across the middle, and the damage panels and the timer would hang where its
// bottom and top are, away from the screen's. In a match they are drawn at the screen's edges
// instead: for a HUD model that sits near the picture's bottom or top the projection in the GX
// state is moved down or up by the band's distance from the edge for that one draw. The move is
// made from nw4r's own per-model draw callbacks (a ScnObj's callback, called just before and just
// after it draws), which only the HUD's models are given, and only while the screen is narrower:
// the routine every model is drawn with is not touched, so it runs as the game's own code (the
// recomp's native draw path takes it only while its first word is the game's). A HUD model is one
// with MuObject's own callback; the name tag and the bubble that follow a fighter have IfPlayer's,
// and stay with the fighter. Which HUD models: the timer's, and a player's panel pieces (the models
// its IfPlayer holds) that sit at the picture's bottom. Only the GX state and the HUD models'
// callback switches are written, none of which the match reads.
//
// Options > Screen > Standard (LOCAL.standard; board card 2484). With Brawl's own Standard the match
// camera is a 4:3 one, which stands about 1.2 times further away, and the HUD fills the 4:3 screen.
// The match cannot have that camera (above), so its picture is drawn from the 16:9 one: the scene
// (the scene root's camera and the match camera) at SCENE_SIZE of the size it has in the 16:9
// picture, which is the size the 4:3 camera gives the fighters, its sides cut off by the screen; and
// everything else (the HUD root's camera, the plugin's 2D) at its full size with the 16:9 picture's
// sides past the screen's, which is where the 4:3 HUD is. The HUD models that follow a fighter are
// placed by the game from the 16:9 camera: they are moved for their draw, the name tag to where the
// fighter is drawn, the bubble and its arrow to the edge the game keeps them at in 4:3. And the game
// places the damage panels of 3 and 4 players further apart in 16:9 than fits a 4:3 screen: they are
// drawn as far apart as it places them in 4:3.
//
// The game shows a bubble only for a fighter outside the 16:9 picture. Between that picture's side and
// the screen's a fighter would be out of sight without one. Those who fly off the side or recover
// from there are through it in a few frames, as on Brawl's own 4:3, and the camera stays as it is.
// For one who stays there the scene is drawn smaller, slowly, down to the size that shows the 16:9
// picture's whole width (what a narrower screen gets without Standard).
#include "local_aspect.h"
#include "online.h"
#include "ppom.h"

namespace LocalAspect {

    // The GX state (*(r2 - 0x5B70), GXSetProjection 0x801F50EC / GXSetViewport 0x801F5484): the
    // projection's kind at +0x528 (0 perspective, 1 orthographic), its six numbers at +0x52C
    // ({m00, m02 or m03, m11, m12 or m13, m22, m23}) and the viewport's width and height at
    // +0x54C / +0x550.
    static const u32 GX_PROJECTION_KIND = 0x528, GX_PROJECTION = 0x52C, GX_VIEWPORT_SIZE = 0x54C;
    // +0x5FC: what GX sends before the next primitive; GXSetProjection sets this bit.
    static const u32 GX_DIRTY = 0x5FC, GX_DIRTY_PROJECTION = 0x08000000;

    typedef void (*CameraFn)(void* camera);
    static CameraFn s_origSetGX;          // gfCamera::setGX 0x80018DE4
    static CameraFn s_origG3dProjection;  // nw4r::g3d::Camera::GXSetProjection 0x801A80CC
    // nw4r::g3d::Camera::GetProjectionTexMtx 0x801A7EF8 (camera, MTX34* out): C_MTXLightOrtho,
    // C_MTXLightFrustum or C_MTXLightPerspective of the camera's data, whose +0x70 flags say which
    // (0x40 orthographic), +0xD4 / +0xD8 hold the texture's translation (transS, transT) and
    // +0xE4 / +0xE8 the viewport's width and height (Camera::GXSetViewport's).
    typedef void (*TexMtxFn)(void* camera, float* out);
    static TexMtxFn s_origProjectionTexMtx;
    static const u32 CAMERA_FLAGS = 0x70, CAMERA_ORTHOGRAPHIC = 0x40, CAMERA_TEX_TRANS = 0xD4,
                     CAMERA_VIEWPORT_SIZE = 0xE4;
    static const u32 SCN_MDL_VTABLE = 0x804663C8;
    // ScnObj: its view matrix at +0x6C (3x4: y at +0x1C, z at +0x2C), its callback at +0xD4.
    static const u32 SCN_VIEW_Y = 0x6C + 0x1C, SCN_VIEW_Z = 0x6C + 0x2C, SCN_CALLBACK = 0xD4;
    static const u32 MU_OBJECT_CALLBACK_VTABLE = 0x80455D18;   // the callback every MuObject model has
    // When a ScnObj calls its callback (ScnMdl::G3dProc 0x801B21E8): +0xD8 the timings (1 before
    // the work, 4 after it) and +0xDA the kinds of work (0x10 drawing the opaque pass, 0x20 the
    // translucent one). Each draw is called with (callback, timing, ScnObj, two words of the pass)
    // through the callback's vtable +0x18 (opaque) or +0x1C (translucent). MuObject::create sets
    // timing 4 and kind 4 (its view-matrix work, 0x800B8350, which acts on timing 4 only) and turns
    // kind 2 on and off; nothing sets the bits below on a MuObject model, so they are ours.
    static const u32 SCN_CB_TIMING = 0xD8, SCN_CB_KINDS = 0xDA;
    static const u8 CB_BEFORE = 1, CB_AFTER = 4;
    static const u16 CB_DRAW = 0x10 | 0x20;
    // MuObject's callback (0xC bytes): its vtable, the callback the model had before (+0x4, called
    // through by each of its entries; only models without one are given the draw callbacks) and
    // its MuObject (+0x8). Its vtable's two draw entries (0x800B805C, 0x800B803C) only call that one.
    static const u32 CALLBACK_BEFORE = 0x4;
    static const u32 MU_CALLBACK_DRAW_OPA = MU_OBJECT_CALLBACK_VTABLE + 0x18,
                     MU_CALLBACK_DRAW_XLU = MU_OBJECT_CALLBACK_VTABLE + 0x1C;
    typedef void (*DrawCallbackFn)(void* callback, u32 timing, u8* scn, u32 a, u32 b);
    static DrawCallbackFn s_origDrawOpa, s_origDrawXlu;

    // This frame's (frame(), once a frame): the screen's width over the width the cameras draw
    // for, 1 = draw as the game does; and in a match on a narrower screen how far the 16:9
    // picture's top and bottom are from the screen's, in GX's -1..1, else 0. And how far edge()
    // has moved the projection, and how far a HUD model's draw callback has (until its draw ends).
    static float s_ratio = 1.0f;
    static float s_edge;
    static float s_moved;
    static float s_drawMoved, s_drawMovedX;
    // The HUD's models have the draw callbacks (marked in frame() while one of them is to be moved).
    static bool s_marked;
    // The timer's models this frame: g_IfMngr (*0x805A02D0) +0x44 is the HUD's centre object, whose
    // first seven MuObjects (+0x10..+0x28; a MuObject's ScnMdl is its +0xC) are the timer's digits
    // and its colon. The colon's model is placed at the picture's centre and drawn up there, so
    // where a model is does not say it is the timer's.
    static const u32 IF_MNGR = 0x805A02D0, MNGR_CENTRE = 0x44, CENTRE_TIMER = 0x10, MU_OBJECT_MODEL = 0xC;
    static const int TIMER_MODELS = 7;
    static u32 s_timer[TIMER_MODELS];

    // A player's panel: g_IfMngr +0x4C..+0x58 are the four IfPlayers, whose MuObjects are its
    // +0x28..+0xEC (the damage and its digits, the portrait, the stock icons and count; and the
    // name tag, the bubble and the arrow that follow the fighter, which have IfPlayer's callbacks).
    static const u32 MNGR_PLAYERS = 0x4C, PLAYER_OBJECTS = 0x28, PLAYER_OBJECTS_END = 0xF0;
    static const u32 CALLBACK_OBJECT = 0x8;   // a MuObject's callback's MuObject

    using Online::isPtr;

    // Standard in a match (frame()): the scene's size, of its size in the 16:9 picture (s_ratio: all
    // of that picture's width is on the screen); 0 otherwise.
    static float s_scene;
    // The match camera's distance over the 4:3 one's: the median over 239 moments of 6 replays on 6
    // stages, each played with both cameras; within 5% of it in 4 of 5 of them.
    static const float SCENE_SIZE = 0.835f;
    // A name tag further out than this (the screen's half width is 1) for this many frames makes the
    // scene smaller, by at most this much a frame, and back. Without the wait every recovery was a
    // jolt: 10% smaller within 7 frames and back, 9 times in a match of 3 minutes, where the 4:3
    // camera stays as it is (bug report #1289). The longest stay in that match was 24 frames.
    static const float TAG_SIDE = 0.93f, SCENE_STEP = 0.003f;
    static const int STAYS = 30;
    static int s_stays;     // frames a tag has been there, counted down again after
    // The furthest name tag drawn this frame within the 16:9 picture, from its middle (its half width
    // is 1). Past it the fighter has a bubble.
    static float s_tagX;
    static bool s_drawn;    // the scene was drawn this frame (a frame played again may show nothing)

    // gfSceneRoot (*0x8059FF80) +0x40 is the scene's ScnRoot, +0x44 the HUD's (which the pause screen
    // is in too); a ScnRoot's current camera is its +0xF8 + 0x10C * the byte at +0xF4.
    static const u32 SCENE_ROOT = 0x8059FF80, ROOT_SCENE = 0x40, ROOT_CAMERA = 0xF4,
                     ROOT_CAMERAS = 0xF8, ROOT_CAMERA_SIZE = 0x10C;

    // IfPlayer's callback (vtable 0x8045A3A8) on the models that follow its fighter: where it puts
    // the model in the HUD camera's space (a matrix at +0x4), what the model is at +0x44 (0 the name
    // tag, 1 the bubble's arrow, 2 the bubble, 3 the other thing drawn over a fighter). It places the
    // model at timing 2 only; its two draw entries are empty functions, and the models' timing (2)
    // and kinds of work (1) have none of the bits below.
    static const u32 FOLLOW_CALLBACK_VTABLE = 0x8045A3A8, FOLLOW_KIND = 0x44;
    static const u32 FOLLOW_ARROW = 1, FOLLOW_BUBBLE = 2;
    static const u32 FOLLOW_DRAW_OPA = FOLLOW_CALLBACK_VTABLE + 0x18, FOLLOW_DRAW_XLU = FOLLOW_CALLBACK_VTABLE + 0x1C;
    static DrawCallbackFn s_origFollowOpa, s_origFollowXlu;
    // The furthest from the middle the game puts a bubble in 4:3, in the HUD camera's space
    // (0x804088A0; 37.6 in 16:9, and 19.6 up and down in both).
    static const float BUBBLE_SIDE = 25.6f;
    static const u32 SCN_VIEW_X = 0x6C + 0xC;
    static bool s_followMarked;
    static float s_followX, s_followY;   // how far the draw in progress is moved

    // The players' panels (an IfPlayer's MuObject at +0x30 has the panel's place): from the middle,
    // the game has them at -28.5, -9.5, 9.5 and 27.5 in 16:9 and at -21.5, -7.5, 6.5 and 20.5 in 4:3
    // with 4 players, at 18 and 16 to the sides with 3, and at 10 in both with 2.
    // The one at +0x30 is flung away as the player is KO'd, and stays where it fell once they are out: how far a
    // panel is moved goes by the one at +0x34, which stays in its place (a whole panel jumped to another's).
    static const u32 PLAYER_PANEL = 0x30, PLAYER_STAYS = 0x34;
    static const float PANELS_4 = 21.5f / 28.5f, PANELS_3 = 16.0f / 18.0f;
    static int s_panels;   // the most seen in this match: a player who is out may have none

    // How a camera's picture (its CameraData; null: the match camera, gfCamera) goes on the screen:
    // what its projection's x and y are scaled by.
    static void cameraScale(const void* data, float* x, float* y)
    {
        *x = s_ratio > 1.0f ? 1.0f / s_ratio : 1.0f;
        *y = s_ratio > 1.0f ? 1.0f : s_ratio;
        if (s_scene == 0.0f) return;
        *x = 1.0f / s_ratio;
        *y = 1.0f;
        if (data) {
            const u32 roots = *(u32*)SCENE_ROOT;
            const u32 root = isPtr(roots) ? *(u32*)(roots + ROOT_SCENE) : 0;
            if (!isPtr(root) ||
                (u32)data != root + ROOT_CAMERAS + ROOT_CAMERA_SIZE * *(u8*)(root + ROOT_CAMERA)) return;
        }
        s_drawn = true;
        *x *= s_scene;
        *y = s_scene;
    }

    static void findTimer()
    {
        for (int i = 0; i < TIMER_MODELS; i++) s_timer[i] = 0;
        const u32 mngr = *(u32*)IF_MNGR;
        const u32 centre = isPtr(mngr) ? *(u32*)(mngr + MNGR_CENTRE) : 0;
        if (!isPtr(centre)) return;
        for (int i = 0; i < TIMER_MODELS; i++) {
            const u32 object = *(u32*)(centre + CENTRE_TIMER + 4 * i);
            if (isPtr(object)) s_timer[i] = *(u32*)(object + MU_OBJECT_MODEL);
        }
    }

    // Gives a MuObject's model the draw callbacks (on) or takes them back: only a ScnMdl whose
    // callback is this MuObject's own, with no callback before it.
    static void markModel(u32 object, bool on)
    {
        if (!isPtr(object)) return;
        u8* scn = *(u8**)(object + MU_OBJECT_MODEL);
        if (!isPtr((u32)scn) || *(u32*)scn != SCN_MDL_VTABLE) return;
        const u32 callback = *(u32*)(scn + SCN_CALLBACK);
        if (!isPtr(callback) || *(u32*)callback != MU_OBJECT_CALLBACK_VTABLE ||
            *(u32*)(callback + CALLBACK_BEFORE) != 0 || *(u32*)(callback + CALLBACK_OBJECT) != object) return;
        if (on) {
            scn[SCN_CB_TIMING] |= CB_BEFORE | CB_AFTER;
            *(u16*)(scn + SCN_CB_KINDS) |= CB_DRAW;
        } else {
            scn[SCN_CB_TIMING] &= (u8)~CB_BEFORE;
            *(u16*)(scn + SCN_CB_KINDS) &= (u16)~CB_DRAW;
        }
    }

    // The models edgeOf can move: the timer's and every IfPlayer's MuObjects'. Marked again every
    // frame while needed: a rollback may load the HUD as it was before.
    static void markHud(bool on)
    {
        const u32 mngr = *(u32*)IF_MNGR;
        if (!isPtr(mngr)) return;
        const u32 centre = *(u32*)(mngr + MNGR_CENTRE);
        if (isPtr(centre)) {
            for (int i = 0; i < TIMER_MODELS; i++) markModel(*(u32*)(centre + CENTRE_TIMER + 4 * i), on);
        }
        for (u32 i = 0; i < 4; i++) {
            const u32 player = *(u32*)(mngr + MNGR_PLAYERS + 4 * i);
            if (!isPtr(player)) continue;
            for (u32 at = PLAYER_OBJECTS; at < PLAYER_OBJECTS_END; at += 4) markModel(*(u32*)(player + at), on);
        }
    }

    // gfCameraManager (*0x8059FFC0, made at boot): +0x738 the aspect its cameras are set for (16/9;
    // 4/3 with Options > Screen > Standard on the menus) and +0x73C the video mode's scale (the
    // picture's width of the screen's, 0.974 in P+): their product is the shape the cameras draw for.
    static const u32 CAMERA_MANAGER = 0x8059FFC0, MANAGER_ASPECT = 0x738;

    // The cameras' aspect setter (fn_8001A108: 0 16:9, else 4:3), what Options > Screen runs as the
    // player changes it, and that setting (gmGlobalRecord, GameGlobal+0x24, +0x838: bit 0x80 Wide).
    typedef void (*SetCameraAspectFn)(void* mgr, int standard);
    static const SetCameraAspectFn SET_CAMERA_ASPECT = (SetCameraAspectFn)0x8001A108;
    static const u32 GAME_GLOBAL = 0x805A00E0, GG_RECORD = 0x24, RECORD_SCREEN = 0x838;
    static const u8 SCREEN_WIDE = 0x80;

    // On the main menu the cameras are the shape Options > Screen says. The game keeps the two
    // together itself; Dolphin writes only the setting (GameBridge's WatchScreenSetting: the player's
    // kept choice, as the menu comes up). Left at the boot's 16:9, the menus, the character select
    // and offline matches of a player on Standard were the 16:9 ones pressed into a 4:3 picture
    // after every start of the game (bug report #1108).
    // Only as the main menu comes up and as the setting changes: on Options > Screen the cameras
    // follow the cursor, so the player sees both shapes, and the setting is written as they leave
    // (sora_menu_main+0x16DC8, +0x16EDC). Done every frame, the cameras went back to the setting at
    // once and neither choice changed anything on the screen.
    static void cameraAsSetting()
    {
        static int s_setting = -1;   // the setting the cameras were last made for; -1: not on the main menu
        if (!Online::inScene("muMenuMain")) {
            s_setting = -1;
            return;
        }
        u8* manager = *(u8**)CAMERA_MANAGER;
        const u8* gg = *(const u8**)GAME_GLOBAL;
        const u8* record = gg ? *(const u8**)(gg + GG_RECORD) : NULL;
        if (!manager || !record) return;
        const bool wide = (record[RECORD_SCREEN] & SCREEN_WIDE) != 0;
        if (s_setting == (int)wide) return;
        s_setting = (int)wide;
        if ((*(const float*)(manager + MANAGER_ASPECT) > 1.5f) != wide) SET_CAMERA_ASPECT(manager, !wide);
    }

    // The screen's width over the width the cameras draw for: 1 = draw as the game does.
    static float screenOverGame()
    {
        const float screen = PPOM::g_block.local.aspect;
        const float* game = *(const float**)CAMERA_MANAGER;
        if (!(screen > 0.0f) || !game) return 1.0f;   // 0: no Dolphin value (NaN fails too)
        game = (const float*)((const u8*)game + MANAGER_ASPECT);
        const float ratio = screen / (game[0] * game[1]);
        // Dolphin's own 16:9 modes show the picture within 1% of the cameras' shape (P+'s 69:40
        // against 1.732): that is the game's picture, drawn as it always was. And no screen is
        // half as wide or three times (32:9 is 2.05).
        if (!(ratio >= 0.5f && ratio <= 3.0f) || (ratio > 0.99f && ratio < 1.01f)) return 1.0f;
        return ratio;
    }

    // `cameras`: a camera's projection, whose CameraData is `data` (cameraScale); else the plugin's 2D.
    static void fitProjection(bool cameras, const void* data)
    {
        if (s_ratio == 1.0f) return;
        u8* gx;
        asm volatile("lwz %0, -0x5b70(2)" : "=r"(gx));
        // A camera's orthographic projection is left as it is: the scene, the HUD and the menus
        // are all drawn in perspective, and what the game draws flat through a camera is a copy of
        // the screen (the fades between scenes), which covers the screen as it is.
        if (cameras && *(u32*)(gx + GX_PROJECTION_KIND) != 0) return;
        // The whole picture only: a camera drawing into a smaller viewport draws a texture.
        const float* size = (const float*)(gx + GX_VIEWPORT_SIZE);
        if (size[0] < 600.0f || size[1] < 440.0f) return;
        float x, y;
        if (cameras || s_scene == 0.0f) {
            cameraScale(data, &x, &y);
        } else {
            x = 1.0f / s_ratio;   // Standard: with the HUD
            y = 1.0f;
        }
        float* p = (float*)(gx + GX_PROJECTION);
        p[0] *= x;
        p[1] *= x;
        p[2] *= y;
        p[3] *= y;
    }

    // Moves the projection in the GX state up (positive) or down by `by` of GX's -1..1, and to the
    // right by `right`. A perspective projection's second and fourth numbers are subtracted from
    // x / -z and y / -z, an orthographic one's added to x and y.
    static void moveProjection(float by, float right = 0.0f)
    {
        u8* gx;
        asm volatile("lwz %0, -0x5b70(2)" : "=r"(gx));
        float* p = (float*)(gx + GX_PROJECTION);
        if (*(u32*)(gx + GX_PROJECTION_KIND) == 0) {
            p[1] -= right;
            p[3] -= by;
        } else {
            p[1] += right;
            p[3] += by;
        }
        *(u32*)(gx + GX_DIRTY) |= GX_DIRTY_PROJECTION;
    }

    // IfPlayer's callback of a model that follows a fighter, or 0: the model's own callback, or the
    // one MuObject's calls first. A MuObject that gets a callback of its own (0x800B20B0, 0x800B21C4)
    // keeps the model's as the one before it, as all of these have on vBrawl (bug report #1141).
    static u32 followOf(u32 callback)
    {
        if (isPtr(callback) && *(u32*)callback == MU_OBJECT_CALLBACK_VTABLE) {
            callback = *(u32*)(callback + CALLBACK_BEFORE);
        }
        return isPtr(callback) && *(u32*)callback == FOLLOW_CALLBACK_VTABLE ? callback : 0;
    }

    // Gives the models that follow a fighter their draw callbacks (on) or takes them back. Behind
    // MuObject's callback they are reached through its draw entries, which call the one before it;
    // its own timing (4) is then left on.
    static void markFollow(bool on)
    {
        const u32 mngr = *(u32*)IF_MNGR;
        if (!isPtr(mngr)) return;
        for (u32 i = 0; i < 4; i++) {
            const u32 player = *(u32*)(mngr + MNGR_PLAYERS + 4 * i);
            if (!isPtr(player)) continue;
            for (u32 at = PLAYER_OBJECTS; at < PLAYER_OBJECTS_END; at += 4) {
                const u32 object = *(u32*)(player + at);
                if (!isPtr(object)) continue;
                u8* scn = *(u8**)(object + MU_OBJECT_MODEL);
                if (!isPtr((u32)scn) || *(u32*)scn != SCN_MDL_VTABLE) continue;
                const u32 callback = *(u32*)(scn + SCN_CALLBACK);
                const u32 follow = followOf(callback);
                if (!follow) continue;
                if (on) {
                    scn[SCN_CB_TIMING] |= CB_BEFORE | CB_AFTER;
                    *(u16*)(scn + SCN_CB_KINDS) |= CB_DRAW;
                } else {
                    scn[SCN_CB_TIMING] &= (u8)~(follow == callback ? CB_BEFORE | CB_AFTER : CB_BEFORE);
                    *(u16*)(scn + SCN_CB_KINDS) &= (u16)~CB_DRAW;
                }
            }
        }
    }

    static const u8* panelModel(u32 player, u32 piece = PLAYER_PANEL)
    {
        const u32 object = isPtr(player) ? *(u32*)(player + piece) : 0;
        const u32 scn = isPtr(object) ? *(u32*)(object + MU_OBJECT_MODEL) : 0;
        return isPtr(scn) && *(u32*)scn == SCN_MDL_VTABLE ? (const u8*)scn : 0;
    }

    static void countPanels()
    {
        const u32 mngr = *(u32*)IF_MNGR;
        if (!isPtr(mngr)) return;
        int n = 0;
        for (u32 i = 0; i < 4; i++) {
            const u8* scn = panelModel(*(u32*)(mngr + MNGR_PLAYERS + 4 * i));
            if (scn && *(const float*)(scn + SCN_VIEW_Z) < -1.0f) n++;   // 0: not a player of this match
        }
        if (n > s_panels) s_panels = n;
    }

    // Standard in a match: the next frame's scene size, from this frame's name tags.
    static void frameStandard(bool on)
    {
        if (!on) {
            s_scene = 0.0f;
            s_stays = 0;
        } else if (s_scene == 0.0f) {
            s_scene = SCENE_SIZE;
        } else if (s_drawn) {
            float size = SCENE_SIZE;
            if (s_tagX * size > TAG_SIDE * s_ratio) {
                if (s_stays < 2 * STAYS) s_stays++;
                if (s_stays >= STAYS) size = TAG_SIDE * s_ratio / s_tagX;
            } else if (s_stays > 0) {
                s_stays--;
            }
            if (size < s_scene - SCENE_STEP) size = s_scene - SCENE_STEP;
            if (size > s_scene + SCENE_STEP) size = s_scene + SCENE_STEP;
            if (size < s_ratio) size = s_ratio;
            s_scene = size;
        }
        s_tagX = 0.0f;
        s_drawn = false;
    }

    void frame()
    {
        cameraAsSetting();
        s_ratio = screenOverGame();
        const bool match = Online::inScene("scMelee");
        const bool standard = match && s_ratio < 1.0f && PPOM::g_block.local.standard != 0;
        frameStandard(standard);
        if (standard) countPanels();
        else s_panels = 0;
        if (standard) {
            if (s_origFollowOpa) {
                markFollow(true);
                s_followMarked = true;
            }
        } else if (s_followMarked) {
            if (match) markFollow(false);
            s_followMarked = false;
        }
        s_edge = s_ratio < 1.0f && match && !standard ? 1.0f - s_ratio : 0.0f;
        if (s_edge != 0.0f || panelSpacing() != 1.0f) {
            findTimer();
            if (s_origDrawOpa) {
                markHud(true);
                s_marked = true;
            }
        } else if (s_marked) {
            // Nothing to move any more: the HUD's models go back to no draw callbacks. Out of the
            // match the HUD is gone with them.
            if (match) markHud(false);
            s_marked = false;
        }
    }

    float wider() { return s_ratio > 1.0f ? s_ratio : 1.0f; }

    bool standard() { return s_scene != 0.0f; }

    float across(float x) { return s_scene != 0.0f ? 320.0f + (x - 320.0f) * s_ratio : x; }

    float panelSpacing()
    {
        if (s_scene == 0.0f || s_panels < 3) return 1.0f;
        return s_panels == 3 ? PANELS_3 : PANELS_4;
    }

    void fit()
    {
        fitProjection(false, 0);
        s_moved = 0.0f;
    }

    void edge(int side)
    {
        const float to = (float)side * s_edge;
        if (to == s_moved) return;
        moveProjection(to - s_moved);
        s_moved = to;
    }

    // Where a model drawn now belongs on a narrower screen: -1 the bottom edge, 1 the top, 0 where
    // it is. The top: the timer's models. The bottom: a player's panel pieces, which are the
    // models of its IfPlayer's MuObjects that sit at the 16:9 picture's bottom (an IfPlayer's
    // other pieces, and every other HUD object's models wherever they are, the countdown and
    // GAME! too, stay in the picture). The HUD's models are in the HUD camera's space; the
    // picture's half height there is the depth over the projection's y scale (the GX state's,
    // which fitProjection made smaller by the band's height).
    // `*player`: whose panel, for -1.
    static int edgeOf(const u8* scn, u32* player)
    {
        if (!isPtr((u32)scn) || *(u32*)scn != SCN_MDL_VTABLE) return 0;
        const u32 callback = *(u32*)(scn + SCN_CALLBACK);
        if (!isPtr(callback) || *(u32*)callback != MU_OBJECT_CALLBACK_VTABLE) return 0;
        if (*(u32*)(callback + CALLBACK_BEFORE) != 0) return 0;   // a model that follows a fighter (followOf)
        for (int i = 0; i < TIMER_MODELS; i++) {
            if ((u32)scn == s_timer[i]) return 1;
        }
        u8* gx;
        asm volatile("lwz %0, -0x5b70(2)" : "=r"(gx));
        if (*(u32*)(gx + GX_PROJECTION_KIND) != 0) return 0;
        const float depth = -*(const float*)(scn + SCN_VIEW_Z);
        if (!(depth > 1.0f)) return 0;
        // y in the 16:9 picture's -1..1: the damage panels are at -0.71, the stock icons at -0.67.
        // (With Standard the HUD's y is not scaled.)
        const float y = *(const float*)(scn + SCN_VIEW_Y) * ((const float*)(gx + GX_PROJECTION))[2] /
                        (depth * (s_scene != 0.0f ? 1.0f : s_ratio));
        if (!(y < -0.5f)) return 0;
        const u32 object = *(u32*)(callback + CALLBACK_OBJECT);
        const u32 mngr = *(u32*)IF_MNGR;
        if (!isPtr(mngr)) return 0;
        for (u32 i = 0; i < 4; i++) {
            const u32 of = *(u32*)(mngr + MNGR_PLAYERS + 4 * i);
            if (!isPtr(of)) continue;
            for (u32 at = PLAYER_OBJECTS; at < PLAYER_OBJECTS_END; at += 4) {
                if (*(u32*)(of + at) != object) continue;
                *player = of;
                return -1;
            }
        }
        return 0;
    }

    // A marked HUD model's draw, just before it (moves the projection for it) and just after it
    // (moves it back). Then MuObject's own entry, which calls the callback before it (IfPlayer's, on
    // the models that follow a fighter: followCallback; else none).
    static void drawCallback(u32 timing, u8* scn)
    {
        if (timing == CB_BEFORE) {
            const float spacing = panelSpacing();
            u32 player = 0;
            const int side = s_edge != 0.0f || spacing != 1.0f ? edgeOf(scn, &player) : 0;
            if (side == 0) return;
            s_drawMoved = (float)side * s_edge;
            const u8* panel = side < 0 && spacing != 1.0f ? panelModel(player, PLAYER_STAYS) : 0;
            if (panel) {
                u8* gx;
                asm volatile("lwz %0, -0x5b70(2)" : "=r"(gx));
                s_drawMovedX = *(const float*)(panel + SCN_VIEW_X) * (spacing - 1.0f) *
                               ((const float*)(gx + GX_PROJECTION))[0] / -*(const float*)(scn + SCN_VIEW_Z);
            }
            moveProjection(s_drawMoved, s_drawMovedX);
        } else if (timing == CB_AFTER && (s_drawMoved != 0.0f || s_drawMovedX != 0.0f)) {
            moveProjection(-s_drawMoved, -s_drawMovedX);
            s_drawMoved = s_drawMovedX = 0.0f;
        }
    }

    static void hkDrawOpa(void* callback, u32 timing, u8* scn, u32 a, u32 b)
    {
        drawCallback(timing, scn);
        s_origDrawOpa(callback, timing, scn, a, b);
    }

    static void hkDrawXlu(void* callback, u32 timing, u8* scn, u32 a, u32 b)
    {
        drawCallback(timing, scn);
        s_origDrawXlu(callback, timing, scn, a, b);
    }

    // A model that follows a fighter, just before its draw (moves the projection for it) and just
    // after it (moves it back).
    static void followCallback(const u8* callback, u32 timing, const u8* scn)
    {
        u8* gx;
        asm volatile("lwz %0, -0x5b70(2)" : "=r"(gx));
        float* p = (float*)(gx + GX_PROJECTION);
        if (timing == CB_BEFORE) {
            if (s_scene == 0.0f || *(u32*)(gx + GX_PROJECTION_KIND) != 0) return;
            const float depth = -*(const float*)(scn + SCN_VIEW_Z);
            if (!(depth > 1.0f)) return;
            const float x = *(const float*)(scn + SCN_VIEW_X), side = x < 0.0f ? -x : x;
            const u32 kind = *(const u32*)(callback + FOLLOW_KIND);
            // To the middle by this much: the scene's size, or in from the 16:9 picture's sides on
            // the line from the middle to the fighter, as the game does for 4:3.
            float to = s_scene;
            if (kind == FOLLOW_ARROW || kind == FOLLOW_BUBBLE) {
                to = side > BUBBLE_SIDE ? BUBBLE_SIDE / side : 1.0f;
            } else {
                const float at = side * p[0] * s_ratio / depth;
                if (at > s_tagX && at < 1.0f) s_tagX = at;
            }
            s_followX = x * (to - 1.0f) * p[0] / depth;
            s_followY = *(const float*)(scn + SCN_VIEW_Y) * (to - 1.0f) * p[2] / depth;
        } else if (timing == CB_AFTER) {
            s_followX = -s_followX;
            s_followY = -s_followY;
        } else {
            return;
        }
        if (s_followX != 0.0f || s_followY != 0.0f) {
            p[1] -= s_followX;
            p[3] -= s_followY;
            *(u32*)(gx + GX_DIRTY) |= GX_DIRTY_PROJECTION;
        }
        if (timing == CB_AFTER) s_followX = s_followY = 0.0f;
    }

    static void hkFollowOpa(void* callback, u32 timing, u8* scn, u32 a, u32 b)
    {
        followCallback((const u8*)callback, timing, scn);
        s_origFollowOpa(callback, timing, scn, a, b);
    }

    static void hkFollowXlu(void* callback, u32 timing, u8* scn, u32 a, u32 b)
    {
        followCallback((const u8*)callback, timing, scn);
        s_origFollowXlu(callback, timing, scn, a, b);
    }

    static void hkSetGX(void* camera)
    {
        s_origSetGX(camera);
        fitProjection(true, 0);
    }

    static void hkG3dProjection(void* camera)
    {
        s_origG3dProjection(camera);
        // A Camera without its data sets nothing (the function returns at once): the projection
        // in the GX state is then an earlier one, already fitted.
        if (*(void**)camera) fitProjection(true, *(void**)camera);
    }

    // The texture matrix of a projection map from a camera that fitProjection fits (perspective,
    // the whole picture), fitted the same way. Its first row gives s and its second t, each as
    // scale * (the projection's row) - trans * z, divided by -z: the scale part is scaled as the
    // projection's x (or y) is, the translation stays.
    static void hkProjectionTexMtx(void* camera, float* m)
    {
        s_origProjectionTexMtx(camera, m);
        if (s_ratio == 1.0f || !m) return;
        const u8* data = *(const u8**)camera;
        if (!data || (*(const u32*)(data + CAMERA_FLAGS) & CAMERA_ORTHOGRAPHIC)) return;
        const float* size = (const float*)(data + CAMERA_VIEWPORT_SIZE);
        if (size[0] < 600.0f || size[1] < 440.0f) return;
        const float* trans = (const float*)(data + CAMERA_TEX_TRANS);
        float x, y;
        cameraScale(data, &x, &y);
        m[0] *= x;
        m[2] = (m[2] + trans[0]) * x - trans[0];
        m[5] *= y;
        m[6] = (m[6] + trans[1]) * y - trans[1];
    }

    void install(CoreApi* api)
    {
        api->syReplaceFunc(0x80018DE4, reinterpret_cast<void*>(hkSetGX), (void**)&s_origSetGX);
        api->syReplaceFunc(0x801A80CC, reinterpret_cast<void*>(hkG3dProjection), (void**)&s_origG3dProjection);
        api->syReplaceFunc(0x801A7EF8, reinterpret_cast<void*>(hkProjectionTexMtx), (void**)&s_origProjectionTexMtx);
        // The HUD's draw callbacks: MuObject's callback vtable's two draw entries (data, not code),
        // only while they are the game's own. Without them the HUD stays in the 16:9 band.
        if (*(u32*)MU_CALLBACK_DRAW_OPA == 0x800B805C && *(u32*)MU_CALLBACK_DRAW_XLU == 0x800B803C) {
            s_origDrawOpa = *(DrawCallbackFn*)MU_CALLBACK_DRAW_OPA;
            s_origDrawXlu = *(DrawCallbackFn*)MU_CALLBACK_DRAW_XLU;
            *(DrawCallbackFn*)MU_CALLBACK_DRAW_OPA = hkDrawOpa;
            *(DrawCallbackFn*)MU_CALLBACK_DRAW_XLU = hkDrawXlu;
        }
        // And IfPlayer's, for Standard; without them a name tag is a little off its fighter there.
        if (*(u32*)FOLLOW_DRAW_OPA == 0x80065450 && *(u32*)FOLLOW_DRAW_XLU == 0x8006544C) {
            s_origFollowOpa = *(DrawCallbackFn*)FOLLOW_DRAW_OPA;
            s_origFollowXlu = *(DrawCallbackFn*)FOLLOW_DRAW_XLU;
            *(DrawCallbackFn*)FOLLOW_DRAW_OPA = hkFollowOpa;
            *(DrawCallbackFn*)FOLLOW_DRAW_XLU = hkFollowXlu;
        }
    }
}
