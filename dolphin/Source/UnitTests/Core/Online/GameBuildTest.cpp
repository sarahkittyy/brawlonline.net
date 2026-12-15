// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// The key of a game build (core/include/BrawlOnline/Online/GameBuild.h): the same for tools/gamecode/game_key.py,
// which makes the keys in server/config/games.json.

#include <algorithm>
#include <array>
#include <string>
#include <string_view>
#include <vector>

#include <gtest/gtest.h>

#include "BrawlOnline/Online/GameBuild.h"

using namespace Online::GameBuild;

namespace
{
std::string Repeat(std::string_view pair)
{
  std::string out;
  for (int i = 0; i < 32; ++i)
    out += pair;
  return out;
}
}  // namespace

TEST(GameBuild, Sha256)
{
  EXPECT_EQ(Sha256Hex(reinterpret_cast<const unsigned char*>("abc"), 3),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
  EXPECT_EQ(Sha256Hex(nullptr, 0),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
}

TEST(GameBuild, TheKeyOfABuild)
{
  // game_key.py make_key("Cobalt", "ab" * 32, ["01" * 32, "", "02" * 32, "03" * 32]).
  const std::array<std::string, 4> codesets = {Repeat("01"), "", Repeat("02"), Repeat("03")};
  EXPECT_EQ(MakeKey("Cobalt", Repeat("ab"), codesets), "Cobalt:0adfa62002f051c4dae5ebbb4c08298e");
  // Every part counts: the folder (the key's own first part), the boot file, each codeset and
  // which one it is.
  EXPECT_EQ(MakeKey("P+Ex", Repeat("ab"), codesets), "P+Ex:0adfa62002f051c4dae5ebbb4c08298e");
  EXPECT_NE(MakeKey("Cobalt", Repeat("ac"), codesets), MakeKey("Cobalt", Repeat("ab"), codesets));
  auto other = codesets;
  std::swap(other[0], other[2]);
  EXPECT_NE(MakeKey("Cobalt", Repeat("ab"), other), MakeKey("Cobalt", Repeat("ab"), codesets));
  other = codesets;
  other[1] = Repeat("04");
  EXPECT_NE(MakeKey("Cobalt", Repeat("ab"), other), MakeKey("Cobalt", Repeat("ab"), codesets));
  // A game without a folder on the card has no key.
  EXPECT_EQ(MakeKey("", Repeat("ab"), codesets), "");
  // A boot file that could not be read is "-", as a missing codeset.
  EXPECT_EQ(MakeKey("Cobalt", "", {}), MakeKey("Cobalt", "", {"", "", "", ""}));
  EXPECT_EQ(MakeKey("Cobalt", "", {}).size(), std::string("Cobalt:").size() + 32);
}

TEST(GameBuild, WhereTheCodesetsAre)
{
  // The folder itself first, then each folder above it: Combo Mode loads its files from
  // "/ComboMode+/rsbe/" and its codes from "/ComboMode+/" (game_key.py code_folders).
  EXPECT_EQ(CodeFolders("Project+"), (std::vector<std::string>{"Project+"}));
  EXPECT_EQ(CodeFolders("ComboMode+/rsbe"), (std::vector<std::string>{"ComboMode+/rsbe", "ComboMode+"}));
  EXPECT_EQ(CodeFolders("a/b/c"), (std::vector<std::string>{"a/b/c", "a/b", "a"}));
  EXPECT_TRUE(CodeFolders("").empty());
}

namespace
{
// REX's card's files (bug report #723): CosmeticXX.dat is "COSC" with the name at 0x20,
// CSSSlotXX.dat "CSSC" with the kind at 0x10 and the cosmetic at 0x13.
ConfigFile Cosmetic(std::string file, std::string_view name)
{
  std::vector<u8> bytes(0x40, 0);
  std::copy_n("COSC", 4, bytes.begin());
  std::copy(name.begin(), name.end(), bytes.begin() + 0x20);
  return {std::move(file), bytes};
}

ConfigFile CssSlot(std::string file, u8 kind, u8 cosmetic)
{
  std::vector<u8> bytes(0x60, 0);
  std::copy_n("CSSC", 4, bytes.begin());
  bytes[0x10] = kind;
  bytes[0x13] = cosmetic;
  return {std::move(file), bytes};
}
}  // namespace

TEST(GameBuild, AModNamesItsOwnCharacters)
{
  const std::vector<ConfigFile> cosmetics = {
      Cosmetic("Cosmetic2E.dat", "Lyn"),         Cosmetic("Cosmetic3E.dat", "Dr. Mario"),
      Cosmetic("Cosmetic31.dat", "Mega Man X"),  Cosmetic("Cosmetic34.dat", "Isaac"),
      Cosmetic("Cosmetic4F.dat", "Cloud"),       Cosmetic("cosmetic8b.DAT", "Sephiroth"),
      Cosmetic("Cosmetic24.dat", "Roy"),         Cosmetic("Cosmetic3F.dat", "Young Link"),
      Cosmetic("Cosmetic30.dat", "Giga Bowser"),
  };
  const std::vector<ConfigFile> slots = {
      CssSlot("CSSSlot2A.dat", 0x34, 0x2E),  // Lyn
      CssSlot("CSSSlot3C.dat", 0x34, 0x34),  // a later slot of the same kind does not rename it
      CssSlot("CSSSlot3E.dat", 0x36, 0x3E),  // Dr. Mario
      CssSlot("CSSSlot31.dat", 0x37, 0x31),  // Mega Man X
      CssSlot("CSSSlot34.dat", 0x3A, 0x34),  // Isaac
      CssSlot("CSSSlot2D.dat", 0x32, 0x24),  // Roy
      // From slot 0x40 the kind is the slot's own and 0x10 the records' character (Ike's for
      // Cloud): not a name for kind 0x25.
      CssSlot("CSSSlot4F.dat", 0x25, 0x4F),
      // Young Link's slot plays Link (0x02), whose own slot comes first and has no cosmetic file;
      // Link's L-load is kind 0x3F, which no slot plays.
      CssSlot("CSSSlot3F.dat", 0x02, 0x3F),
      CssSlot("CSSSlot02.dat", 0x02, 0x02),
  };
  const CharacterNames names = MakeCharacterNames(slots, cosmetics);
  EXPECT_EQ(names[0x34], "Lyn");
  EXPECT_EQ(names[0x36], "Dr. Mario");
  EXPECT_EQ(names[0x37], "Mega Man X");
  EXPECT_EQ(names[0x3A], "Isaac");
  EXPECT_EQ(names[0x32], "Roy");
  // From 0x40 the kind is the cosmetic (prod's REX games: 79 and 139 are Cloud and Sephiroth).
  EXPECT_EQ(names[0x4F], "Cloud");
  EXPECT_EQ(names[0x8B], "Sephiroth");
  EXPECT_EQ(names[0x25], "");
  EXPECT_EQ(names[0x3F], "Young Link");
  EXPECT_EQ(names[0x02], "");
  // Below 0x32 (vanilla's kinds) a cosmetic id is not a kind; from 0x32 a kind that a CSS slot
  // plays has that slot's cosmetic, not its own number's (REX's Cosmetic34 is Isaac, kind 0x3A).
  EXPECT_EQ(names[0x2E], "");
  EXPECT_EQ(names[0x30], "");
  EXPECT_EQ(names[0x31], "");
  EXPECT_EQ(names[0x40], "");
}

TEST(GameBuild, OnlyPrintableNamesFromWellFormedFiles)
{
  ConfigFile odd = Cosmetic("Cosmetic40.dat", "  Pok\xC3\xA9mon\tX  ");
  ConfigFile long_name = Cosmetic("Cosmetic41.dat", "");
  std::fill(long_name.bytes.begin() + 0x20, long_name.bytes.end(), 'a');
  ConfigFile bad_magic = Cosmetic("Cosmetic42.dat", "Nobody");
  bad_magic.bytes[0] = 'X';
  ConfigFile short_file = Cosmetic("Cosmetic43.dat", "Short");
  short_file.bytes.resize(0x20);
  const std::vector<ConfigFile> cosmetics = {odd,
                                             long_name,
                                             bad_magic,
                                             short_file,
                                             Cosmetic("Cosmetic44", "No extension"),
                                             Cosmetic("CosmeticXY.dat", "Not hex"),
                                             Cosmetic("Cosmetic045.dat", "Three digits")};
  const CharacterNames names = MakeCharacterNames({}, cosmetics);
  EXPECT_EQ(names[0x40], "PokmonX");
  EXPECT_EQ(names[0x41], std::string(0x20, 'a'));
  EXPECT_EQ(names[0x42], "");
  EXPECT_EQ(names[0x43], "");
  EXPECT_EQ(names[0x44], "");
  EXPECT_EQ(names[0x45], "");
  // No configs (P+, vBrawl): no names.
  for (const std::string& name : MakeCharacterNames({}, {}))
    EXPECT_EQ(name, "");
}
