// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// Which of this machine's skins is the one another player picked (Core/Online/Skins, docs/design/skins-library.md
// §8.1), from the launcher's Online/skins.json.

#include <string>

#include <gtest/gtest.h>

#include "BrawlOnline/Online/Skins.h"
#include "Common/CommonPaths.h"
#include "Common/FileUtil.h"

using namespace Online;

namespace
{
constexpr u8 FOX = 7;
const std::string A = "aaaaaaaaaaaa", B = "bbbbbbbbbbbb", C = "cccccccccccc", D = "dddddddddddd", E = "eeeeeeeeeeee",
                  F = "ffffffffffff", G = "abababababab", MOD = "123456789abc";

class SkinsTest : public ::testing::Test
{
protected:
  void SetUp() override
  {
    m_dir = File::CreateTempDir();
    ASSERT_FALSE(m_dir.empty());
    File::SetUserPath(D_USER_IDX, m_dir + DIR_SEP);
    ASSERT_TRUE(File::CreateFullPath(File::GetUserPath(D_ONLINE_IDX)));
    const auto own = [](int slot, int base, bool online, const std::string& ids) {
      return R"({"kind":7,"slot":)" + std::to_string(slot) + R"(,"baseSlot":)" + std::to_string(base) +
             R"(,"online":)" + (online ? "true" : "false") + R"(,"ids":")" + ids + "\"}";
    };
    const std::string text = R"({"version":1,"own":[)" + own(18, 1, true, A + MOD) + "," + own(19, 2, false, B) + "," +
                             own(20, 2, true, "not ids") + R"(],"replaced":[)" +
                             R"({"kind":7,"slot":128,"costumes":[6,12],"ids":")" + C + D + R"(","pictures":"p"},)" +
                             R"({"kind":7,"slot":129,"costumes":[],"ids":")" + E + R"("},)" +
                             R"({"kind":7,"slot":130,"costumes":[0,3],"baseSlot":3,"ids":")" + G + "\"}]}";
    ASSERT_TRUE(File::WriteStringToFile(File::GetUserPath(D_ONLINE_IDX) + "skins.json", text));
  }
  void TearDown() override { File::DeleteDirRecursively(m_dir); }

  std::string m_dir;
};

void ExpectShown(u8 costume, const std::string& ids, int css_slot, int marker, int look)
{
  const auto s = Skins::Find(FOX, costume, ids);
  ASSERT_TRUE(s) << ids;
  EXPECT_EQ(s->css_slot, css_slot) << ids;
  EXPECT_EQ(s->marker, marker) << ids;
  EXPECT_EQ(s->look, look) << ids;
}
}  // namespace

// (One test: the file is read at most once a second.)
TEST_F(SkinsTest, ThePlayersSkinsAndTheirs)
{
  // What a pick of this player's says.
  EXPECT_EQ(Skins::IdsForPick(FOX, 1, 18), A + MOD);
  EXPECT_EQ(Skins::IdsForPick(FOX, 2, 19), "");   // not online
  EXPECT_EQ(Skins::IdsForPick(FOX, 2, 20), "");   // no ids
  EXPECT_EQ(Skins::IdsForPick(FOX, 1, 0), "");    // the stock costume
  EXPECT_EQ(Skins::IdsForPick(FOX, 12, 0), C + D);
  EXPECT_EQ(Skins::IdsForPick(8, 1, 18), "");

  // In the place of a costume the others see as another: by its marker (the costume 0 is a slot like any).
  EXPECT_EQ(Skins::IdsForPick(FOX, 3, 130), G);
  const auto map = Skins::SlotMap();
  ASSERT_EQ(map.size(), 4u);
  EXPECT_EQ(map[0].slot, 18);
  EXPECT_EQ(map[0].marker, 0);
  EXPECT_EQ(map[3].slot, 0);
  EXPECT_EQ(map[3].base_slot, 3);
  EXPECT_EQ(map[3].marker, 130);

  // The same file: in whichever slot, and whichever costume it stands for there.
  ExpectShown(1, A, 18, 18, 18);
  ExpectShown(4, A + F, 18, 18, 18);
  // The same mod in another file: only for the same costume (its skeleton).
  ExpectShown(1, F + MOD, 18, 18, 18);
  EXPECT_FALSE(Skins::Find(FOX, 4, F + MOD));
  // In the place of a costume: that costume needs nothing more, another one its marker's file.
  ExpectShown(6, C, 6, 0, 128);
  ExpectShown(12, F + D, 12, 0, 128);
  ExpectShown(3, C, 6, 128, 128);
  EXPECT_FALSE(Skins::Find(FOX, 3, F + D));
  // Nothing of the kind here: another skin, another fighter, one that may not show online, one in no costume.
  EXPECT_FALSE(Skins::Find(FOX, 1, F));
  EXPECT_FALSE(Skins::Find(FOX, 1, ""));
  EXPECT_FALSE(Skins::Find(8, 1, A));
  EXPECT_FALSE(Skins::Find(FOX, 2, B));
  EXPECT_FALSE(Skins::Find(FOX, 0, E));

  // A costume a skin has the place of looks like that skin whoever picks it.
  EXPECT_EQ(Skins::LookOfCostume(FOX, 12), 128);
  EXPECT_EQ(Skins::LookOfCostume(FOX, 1), 0);
  EXPECT_EQ(Skins::LookOfCostume(8, 12), 0);

  EXPECT_EQ(Skins::PicturesFor(Skins::OWN_PICTURES | u32(FOX) << 8 | 128), "p");
  EXPECT_EQ(Skins::PicturesFor(Skins::OWN_PICTURES | u32(FOX) << 8 | 18), "");

  // For the log.
  EXPECT_EQ(Skins::Describe(FOX, 18, 1), "0x07 slot 18 (aaaaaaaaaaaa)");
  EXPECT_EQ(Skins::Describe(FOX, 19, 2), "0x07 slot 19 (bbbbbbbbbbbb), offline only: costume 2 online");
  EXPECT_EQ(Skins::Describe(FOX, 0, 12), "0x07 slot 128 (cccccccccccc), in the place of costume 6");
  EXPECT_EQ(Skins::Describe(8, 18, 1), "0x08 slot 18 ()");
}
