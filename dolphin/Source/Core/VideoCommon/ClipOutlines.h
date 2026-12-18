// SPDX-License-Identifier: GPL-2.0-or-later
#pragma once

#include <algorithm>
#include <atomic>
#include <mutex>
#include <vector>

#include "Common/CommonTypes.h"

namespace ClipOutlines
{
// Brawl's task and model layout follows EmissaryRecomp's g3d_native.cpp (FindCharacterModels).
// Match GX position arrays inside the fighters' MDL0 resources. Stage models, articles and
// shadows can all have normals and skinning too, so the vertex format alone is insufficient.
struct Model
{
  u32 base;
  u32 size;
};

inline bool ValidRange(u32 address, u32 size)
{
  if (address % 4 != 0)
    return false;
  if (address >= 0x80000000 && address < 0x81800000)
    return size <= 0x81800000 - address;
  return address >= 0x90000000 && address < 0x94000000 && size <= 0x94000000 - address;
}

template <typename Read>
std::vector<Model> FighterModels(Read read)
{
  std::vector<Model> models;
  const u32 scheduler = read(0x805A0068);
  if (!ValidRange(scheduler, 0xF8 + 14 * 4))
    return models;

  for (u32 list = 0; list < 14; ++list)
  {
    u32 task = read(scheduler + 0xF8 + list * 4);
    for (u32 n = 0; n < 4096 && ValidRange(task, 0x64); ++n, task = read(task + 0x18))
    {
      if (((read(task + 0x2C) >> 7) & 0xff) != 0xA)  // Category_Fighter
        continue;
      const u32 access = read(task + 0x60);
      if (!ValidRange(access, 0xDC))
        continue;
      const u32 modules = read(access + 0xD8);
      if (!ValidRange(modules, 8))
        continue;
      const u32 model = read(modules + 4);
      if (!ValidRange(model, 0xCC))
        continue;
      for (u32 offset = 0; offset < 0xCC; offset += 4)
      {
        if (offset == 0xB4)  // shadow
          continue;
        const u32 scene = read(model + offset);
        if (!ValidRange(scene, 0xEC))
          continue;
        const u32 mdl = read(scene + 0xE8);
        if (!ValidRange(mdl, 8) || read(mdl) != 0x4D444C30)  // MDL0
          continue;
        const u32 size = read(mdl + 4);
        if (size >= 8 && ValidRange(mdl, size))
          models.push_back({mdl & 0x3fffffff, size});
      }
    }
  }
  return models;
}

// Publish ranges at the game loop boundary. The video thread never walks guest pointers.
class State
{
public:
  void SetStyle(u8 style)
  {
    std::lock_guard lock(m_mutex);
    m_models.clear();
    m_style.store(style, std::memory_order_relaxed);
  }

  template <typename Read>
  void Refresh(Read read)
  {
    if (!m_style.load(std::memory_order_relaxed))
      return;
    auto models = FighterModels(read);
    std::lock_guard lock(m_mutex);
    m_models.swap(models);
  }

  u8 ForArray(u32 address) const
  {
    if (!m_style.load(std::memory_order_relaxed))
      return 0;
    std::lock_guard lock(m_mutex);
    for (const Model& model : m_models)
    {
      if ((address & 0x3fffffff) - model.base < model.size)
        return m_style.load(std::memory_order_relaxed);
    }
    return 0;
  }

private:
  std::atomic<u8> m_style{0};
  mutable std::mutex m_mutex;
  std::vector<Model> m_models;
};

inline State g_state;
}  // namespace ClipOutlines
