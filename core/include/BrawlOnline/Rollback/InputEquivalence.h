// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#pragma once

#include <string_view>

#include "BrawlOnline/Rollback/GameplayRollback.h"

namespace Gprb::InputEquivalence
{
// What the game did with this frame's GameCube pads. Only recognize code we have checked.
// A mod with another pad reader still gets ordinary rollback.
struct Reader
{
  bool main_stick = false;
  bool c_stick = false;
  bool triggers = false;
  std::array<std::array<u8, 2>, 4> actions{};
};

// Whether the running build (Online::GameBuild::Key(), "<folder>:<hash>") is one this was tested
// on: Project+, Cobalt and REX. The others roll back for every difference, even where Read() knows
// their code (docs/gameplay-rollback-status.md, "Corrections the game cannot see").
bool TestedBuild(std::string_view build);
Reader Read(const Guest& g);
bool Same(const Reader& reader, const PadSlots& predicted, const PadSlots& actual);
}  // namespace Gprb::InputEquivalence
