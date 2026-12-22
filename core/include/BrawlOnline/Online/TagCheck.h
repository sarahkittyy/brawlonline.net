// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Slurs in in-game name tags (bug report #936). A player's tag goes to the other players with the
// lock-in, never through the server, so nothing checked it. Now the player's own game asks the
// accounts service (POST /v1/tag-check, the display names' filter) about the tag of a lock-in, and
// the name is left out of the lock-in while the answer is not in, or when it is a slur: every
// machine of the match, its replays and its spectators get the player without a tag name. The
// tag's controls still go. Asked once per tag and run, on a thread of its own.

#pragma once

#include <string>

namespace Online::TagCheck
{
// Whether the local player's tag (UTF-16, as the save has it) may go out with the lock-in. Never
// waits: an unknown tag is asked about and is "no" until the answer. Yes when nobody can say (not
// logged in, the service fails or is older than the check); a failure is asked again a minute later.
bool MayShow(const std::u16string& tag);

// Stops the thread (at exit; waits for a request on its way, a few seconds at most).
void Shutdown();
}  // namespace Online::TagCheck
