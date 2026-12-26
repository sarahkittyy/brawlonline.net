// Syriinge 0.6.0 plugin entry (same convention as P+ v3.2's own plugins and
// Brawlback-Online@project-plus-fork): _prolog(CoreApi*) runs the global constructors,
// installs our hooks and returns the plugin metadata to sy_core.
#include <OS/OSCache.h>
#include <gf/gf_module.h>
#include <sy_core.h>
#include "online.h"

// The fix of P+ 3.2.1's inline hook stubs for our hooks in modules (the loader's fixInlineStub
// and fixStub, game-code/PPOnlineLoader/source/loader.cpp, say what it is). The loader makes it
// for hooks in main.dol as it places them; a hook in a module is placed by sy_core each time the
// module loads, so it is made here, in a module load callback that runs after sy_core's own (it
// is subscribed after sy_core's syInit). Here and not in the loader: nothing of the loader runs
// once its _prolog has returned (a build's waiting room may overwrite it).
namespace RelStubs {
    const u32 LWZ_R0_8 = 0x80010008;    // lwz r0,0x8(r1)
    const u32 LWZ_R0_94 = 0x80010094;   // lwz r0,0x94(r1)
#ifdef WII_NATIVE
    // Each REL load can rewrite both the branch to the hook and the
    // trampoline back into the newly located module. Remember all three
    // kinds of hooks, up to the loader's thunk limit.
    const int MAX = 128;
    static void publishCode(u32 address, u32 size)
    {
        DCFlushRange((void*)address, size);
        ICInvalidateRange((void*)address, size);
    }
#else
    const int MAX = 64;
#endif

    struct Hook {
        u32 offset;
        int moduleId;
        u32 replacement;
#ifdef WII_NATIVE
        void* original;
#endif
    };
    static Hook s_hooks[MAX];
    static int s_count = 0;
    static CoreApi* s_api = 0;

    // A branch's target (`b`/`bl`, relative), or 0.
    static u32 branchTarget(u32 at, u32 link)
    {
        const u32 w = *(const u32*)at;
        if ((w & 0xFC000003) != (0x48000000 | link)) return 0;
        s32 disp = (s32)(w & 0x03FFFFFC);
        if (disp & 0x02000000) disp -= 0x04000000;
        return at + (u32)disp;
    }

    // `target` holds sy_core's "b stub"; the stub's bl, 0x18 bytes in, goes to the loader's thunk
    // for `replacement` (lis r12 / ori r12 with its address). Anything else is left alone.
    static void fix(u32 target, u32 replacement)
    {
        const u32 stub = branchTarget(target, 0);
        if (!stub) return;
        u32* bl = (u32*)(stub + 0x18);
        const u32 thunk = branchTarget((u32)bl, 1);
        if (!thunk) return;
        const u32* t = (const u32*)thunk;
        if (t[0] != (0x3D800000 | (replacement >> 16)) || t[1] != (0x618C0000 | (replacement & 0xFFFF)))
            return;
#ifdef WII_NATIVE
        if (bl[1] == LWZ_R0_8 && bl[3] == LWZ_R0_94) {
            bl[1] = LWZ_R0_94;
            bl[3] = LWZ_R0_8;
        }
        publishCode(stub, 13 * 4);
        publishCode(target, 4);
#else
        if (bl[1] != LWZ_R0_8 || bl[3] != LWZ_R0_94) return;   // v3.2.0's order already
        bl[1] = LWZ_R0_94;
        bl[3] = LWZ_R0_8;
        DCFlushRange(bl, 16);
        ICInvalidateRange(bl, 16);
#endif
    }

    static void onModuleLoaded(gfModuleInfo* info)
    {
        gfModuleHeader* header = info->m_module->header;
        const u32 text = header->getTextSectionAddr();
        for (int i = 0; i < s_count; i++) {
#ifdef WII_NATIVE
            const Hook& h = s_hooks[i];
            if (h.moduleId != (int)header->id) continue;
            const u32 target = text + h.offset;
            // The original is a two-word trampoline for replacements.
            // Simple hooks have only the single branch in the hook record.
            if (!h.replacement) {
                const u32 branch = branchTarget(target, 0);
                if (branch < 0x80000000 || branch >= 0x81800000) continue;
                if (h.original) publishCode((u32)h.original, 8);
                publishCode(branch, 4);
                publishCode(target, 4);
                continue;
            }
            fix(target, h.replacement);
#else
            if (s_hooks[i].moduleId == (int)header->id) fix(text + s_hooks[i].offset, s_hooks[i].replacement);
#endif
        }
    }

    // The plugin uses the loader's CoreApi with a record of the module hooks.
    // Laid out as CoreApi (a class with the same virtual functions in the same order), as the
    // loader's ThunkApi is.
    // (Its functions are defined below the class, not in it: functions defined in a class are
    // inline, and each inline one, the vtable and its RTTI would be a COMDAT group, which elf2rel
    // makes a section of the REL. GameBridge takes a plugin of at most 32 sections.)
    class Api {
    public:
        virtual void syInlineHook(const u32 address, const void* replacement);
        virtual void syInlineHookRel(const u32 offset, const void* replacement, int moduleId);
        virtual void sySimpleHook(const u32 address, const void* replacement);
        virtual void sySimpleHookRel(const u32 offset, const void* replacement, int moduleId);
        virtual void syReplaceFunc(const u32 address, const void* replacement, void** original);
        virtual void syReplaceFuncRel(const u32 offset, const void* replacement, void** original, int moduleId);
        virtual void moduleLoadEventSubscribe(SyringeCore::ModuleLoadCB cb);
    };

    void Api::syInlineHook(const u32 address, const void* replacement)
    {
        s_api->syInlineHook(address, replacement);
    }
    void Api::syInlineHookRel(const u32 offset, const void* replacement, int moduleId)
    {
        s_api->syInlineHookRel(offset, replacement, moduleId);
        if (s_count < MAX) {
            Hook& h = s_hooks[s_count++];
            h.offset = offset;
            h.moduleId = moduleId;
            h.replacement = (u32)replacement;
        }
    }
    void Api::sySimpleHook(const u32 address, const void* replacement)
    {
        s_api->sySimpleHook(address, replacement);
    }
    void Api::sySimpleHookRel(const u32 offset, const void* replacement, int moduleId)
    {
        s_api->sySimpleHookRel(offset, replacement, moduleId);
#ifdef WII_NATIVE
        if (s_count < MAX) s_hooks[s_count++] = {offset, moduleId, 0, nullptr};
#endif
    }
    void Api::syReplaceFunc(const u32 address, const void* replacement, void** original)
    {
        s_api->syReplaceFunc(address, replacement, original);
    }
    void Api::syReplaceFuncRel(const u32 offset, const void* replacement, void** original, int moduleId)
    {
        s_api->syReplaceFuncRel(offset, replacement, original, moduleId);
#ifdef WII_NATIVE
        if (s_count < MAX) s_hooks[s_count++] = {offset, moduleId, 0, original ? *original : nullptr};
#endif
    }
    void Api::moduleLoadEventSubscribe(SyringeCore::ModuleLoadCB cb)
    {
        s_api->moduleLoadEventSubscribe(cb);
    }
    static Api s_wrapped;
}

namespace Syringe {
    const PluginMeta META = {
        "PPOnline",
        "pm_rollback",
        Version("0.1.0"),
        Version(SYRINGE_VERSION)};

    extern "C" {
        typedef void (*PFN_voidfunc)();
        __attribute__((section(".ctors"))) extern PFN_voidfunc _ctors[];
        __attribute__((section(".ctors"))) extern PFN_voidfunc _dtors[];

        const PluginMeta* _prolog(CoreApi* api);
        void _epilog();
        void _unresolved();
    }

    const PluginMeta* _prolog(CoreApi* api)
    {
        for (PFN_voidfunc* ctor = _ctors; *ctor; ctor++) {
            (*ctor)();
        }
        RelStubs::s_api = api;
        Online::install((CoreApi*)&RelStubs::s_wrapped);
        api->moduleLoadEventSubscribe(RelStubs::onModuleLoaded);
        return &META;
    }

    void _epilog()
    {
        for (PFN_voidfunc* dtor = _dtors; *dtor; dtor++) {
            (*dtor)();
        }
    }

    void _unresolved(void) {}
}
