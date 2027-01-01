"""tools/gamecode/hook_room.py: the build fails while there are still a few places left for the plugin's hooks.

A full list showed only as a game that stood still before its first menu (the Wii, 2026-12-31). No toolchain needed.
"""

from __future__ import annotations

import sys

import pytest

from ppharness import paths

ROOT = paths.workspace_root()
sys.path.insert(0, str(ROOT / "tools" / "gamecode"))

import hook_room  # noqa: E402

CALLS = """
    api->syInlineHook(0x8001792C, a); api->syInlineHookRel(0x16524, a, 2);
    api->sySimpleHook(0x80110550, b); if (x) api->sySimpleHookRel(0x1490,
        b, 11);
    api->syReplaceFunc(0x8002A210, c, &d); api->syReplaceFuncRel(0x434, c, &d, 10);
    api->moduleLoadEventSubscribe(loaded);
"""
PASSED_ON = """
    virtual void sySimpleHook(const u32 address, const void* replacement);
    void Api::sySimpleHook(const u32 address, const void* r) { s_api->sySimpleHook(address, r); }
"""


def test_every_kind_of_hook_is_counted_once() -> None:
    assert hook_room.count(CALLS + PASSED_ON, native=False) == (7, 1)    # a PC records inline hooks in modules only
    assert hook_room.count(CALLS + PASSED_ON, native=True) == (7, 3)


@pytest.mark.parametrize("used, says", [(120, None), (121, "7 left"), (128, "0 left"), (129, "1 too many")])
def test_low_is_a_failure_before_full_is(used: int, says: str | None) -> None:
    found = hook_room.problems("Hook thunks", used, 128, "THUNKS")
    assert found is None if says is None else says in str(found)


def test_the_sizes_are_still_where_the_check_reads_them() -> None:
    code = ROOT / "game-code"
    loader = (code / "PPOnlineLoader/source/loader.cpp").read_text(encoding="utf-8")
    record = (code / "PPOnline/source/rel.cpp").read_text(encoding="utf-8")
    with pytest.raises(SystemExit):                     # a Wii's and a PC's: the compiler leaves one of them
        hook_room.size(loader, "THUNKS")
    assert hook_room.size(loader.split("#else\n    const int THUNKS")[0], "THUNKS") >= 128
    assert hook_room.size(record.split("#else\n    const int MAX")[0], "MAX") >= 64
