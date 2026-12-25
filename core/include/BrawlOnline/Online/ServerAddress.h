// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The matchmaking server's IPv4 address, also while the player's DNS fails (bug report #1047: for
// three minutes no lookup of mm.brawlonline.net worked on a connection that still carried
// everything else, and every search said the server could not be reached).
//
// Every lookup asks DNS first. An answer is kept, in memory and in the online folder's
// server-address.json, and is used only when a later lookup of the same name fails: a server that
// moved is found as before as soon as DNS answers.

#pragma once

#include <functional>
#include <string>

#include <enet/enet.h>

namespace Online::ServerAddress
{
// Sets `address->host` for `host` (a name or an IPv4 address); the port is left alone. False: the
// lookup failed and no earlier one is kept. Can block for seconds while DNS is broken, so never
// call it under a lock the game thread takes.
bool Resolve(const std::string& host, ENetAddress* address);

// What to hand to code that looks `host` up itself: the kept address as text if the last lookup of
// `host` failed and one is kept, else `host`. Never blocks.
std::string TextFor(const std::string& host);

// The tests' DNS (nullptr: the system's), which also forgets what is in memory.
using Lookup = std::function<bool(const std::string& host, ENetAddress* address)>;
void SetLookupForTesting(Lookup lookup);
}  // namespace Online::ServerAddress
