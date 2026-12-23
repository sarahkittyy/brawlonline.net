// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

// A card played through the launcher's overlay (IOS/SDIO/SDCardStorage): the card file is never
// written, and what the game writes is kept in a file of its own, for the launcher to put on the
// card later (ppo-skins card_writes.rs) and for the card's next boot in the same Dolphin.

#include <cstring>
#include <string>
#include <vector>

#include <gtest/gtest.h>

#include "Common/FileUtil.h"
#include "Common/IOFile.h"
#include "Core/IOS/SDIO/SDCardStorage.h"

using IOS::HLE::SDCardOverlayStorage;

namespace
{
template <typename T>
void Put(std::string* out, T value)
{
  out->append(reinterpret_cast<const char*>(&value), sizeof(value));
}

class SDCardOverlayTest : public testing::Test
{
protected:
  SDCardOverlayTest() : m_dir(File::CreateTempDir())
  {
    m_card = m_dir + "/sd.raw";
    m_overlay = m_dir + "/p.overlay";
    m_writes = m_dir + "/p.writes";
    m_image.resize(64 * 1024);
    for (size_t i = 0; i < m_image.size(); ++i)
      m_image[i] = static_cast<char>(i * 7);
    File::WriteStringToFile(m_card, m_image);
    // One range: 512 bytes of 0xEE at 4096.
    std::string overlay = "BOSDOVL1";
    Put<u32>(&overlay, 1);
    Put<u32>(&overlay, 0);
    Put<u64>(&overlay, 4096);
    Put<u32>(&overlay, 512);
    Put<u32>(&overlay, 0);
    overlay.append(512, '\xEE');
    File::WriteStringToFile(m_overlay, overlay);
  }
  ~SDCardOverlayTest() override { File::DeleteDirRecursively(m_dir); }

  std::shared_ptr<SDCardOverlayStorage> Open()
  {
    std::string error;
    auto card = SDCardOverlayStorage::Open(m_card, m_overlay, &error);
    EXPECT_TRUE(card) << error;
    EXPECT_TRUE(card->KeepWritesIn(m_writes));
    return card;
  }
  static std::string Read(SDCardOverlayStorage& card, u64 offset, u64 size)
  {
    std::string out(size, '\0');
    EXPECT_TRUE(card.Read(offset, reinterpret_cast<u8*>(out.data()), size));
    return out;
  }
  static void Write(SDCardOverlayStorage& card, u64 offset, const std::string& bytes)
  {
    EXPECT_TRUE(card.Write(offset, reinterpret_cast<const u8*>(bytes.data()), bytes.size()));
  }
  static std::string Entry(u64 offset, const std::string& bytes)
  {
    std::string out;
    Put<u64>(&out, offset);
    Put<u32>(&out, static_cast<u32>(bytes.size()));
    return out + bytes;
  }
  static std::string Contents(const std::string& path)
  {
    std::string out;
    EXPECT_TRUE(::File::ReadFileToString(path, out));
    return out;
  }

  std::string m_dir, m_card, m_overlay, m_writes, m_image;
};
}  // namespace

TEST_F(SDCardOverlayTest, TheGamesWritesAreKeptBesideTheCard)
{
  const std::string a(512, 'a'), b(1024, 'b');
  {
    auto card = Open();
    Write(*card, 1024, a);
    Write(*card, 4096 - 512, b);  // half on the card, half on the overlay's range
    EXPECT_EQ(Read(*card, 1024, 512), a);
    EXPECT_EQ(Read(*card, 4096 - 512, 1024), b);
    EXPECT_EQ(Read(*card, 0, 1024), m_image.substr(0, 1024));
    EXPECT_FALSE(card->Write(m_image.size() - 256, reinterpret_cast<const u8*>(a.data()), 512));
  }
  EXPECT_EQ(Contents(m_card), m_image);
  EXPECT_EQ(Contents(m_writes), "BOSDWRT1" + Entry(1024, a) + Entry(4096 - 512, b));
}

TEST_F(SDCardOverlayTest, TheNextBootOfTheCardHasThem)
{
  const std::string a(512, 'a'), b(512, 'b'), c(512, 'c');
  {
    auto card = Open();
    Write(*card, 1024, a);
    Write(*card, 2048, b);
  }
  // Dolphin ended in the middle of the last write: that one is dropped, the next goes in its place.
  const std::string whole = Contents(m_writes);
  File::WriteStringToFile(m_writes, whole.substr(0, whole.size() - 100));
  {
    auto card = Open();
    EXPECT_EQ(Read(*card, 1024, 512), a);
    EXPECT_EQ(Read(*card, 2048, 512), m_image.substr(2048, 512));
    EXPECT_EQ(Read(*card, 4096, 512), std::string(512, '\xEE'));
    Write(*card, 8192, c);
  }
  EXPECT_EQ(Contents(m_writes), "BOSDWRT1" + Entry(1024, a) + Entry(8192, c));
  EXPECT_EQ(Contents(m_card), m_image);
}

// Version 3: a card larger than its image, so that skins have room on a build's full card.
TEST_F(SDCardOverlayTest, ACardMadeLarger)
{
  const u64 image = m_image.size(), size = image + 8192;
  const auto overlay = [&](u64 card_size) {
    std::string out = "BOSDOVL3";
    Put<u32>(&out, 3);
    Put<u32>(&out, 0);
    Put<u64>(&out, card_size);
    Put<u64>(&out, 1024);  // 1024 zeros on the image
    Put<u32>(&out, 1024);
    Put<u32>(&out, 0xFFFFFFFE);
    Put<u64>(&out, image - 512);  // half on the image, half past its end
    Put<u32>(&out, 1024);
    Put<u32>(&out, 0xFFFFFFFF);
    out.append(1024, '\xEE');
    Put<u64>(&out, size - 512);  // the card's last sector
    Put<u32>(&out, 512);
    Put<u32>(&out, 0xFFFFFFFF);
    return out.append(512, '\xDD');
  };
  File::WriteStringToFile(m_overlay, overlay(size));
  const std::string a(1024, 'a');
  {
    auto card = Open();
    EXPECT_EQ(card->GetSize(), size);
    EXPECT_EQ(Read(*card, 512, 2048),
              m_image.substr(512, 512) + std::string(1024, '\0') + m_image.substr(2048, 512));
    EXPECT_EQ(Read(*card, image - 1024, 2560),
              m_image.substr(image - 1024, 512) + std::string(1024, '\xEE') + std::string(1024, '\0'));
    EXPECT_EQ(Read(*card, size - 1024, 1024), std::string(512, '\0') + std::string(512, '\xDD'));
    Write(*card, image + 2048, a);
    EXPECT_EQ(Read(*card, image + 2048, 1536), a + std::string(512, '\0'));
    EXPECT_FALSE(card->Write(size - 512, reinterpret_cast<const u8*>(a.data()), 1024));
    u8 past[1024];
    EXPECT_FALSE(card->Read(size - 512, past, sizeof(past)));
  }
  EXPECT_EQ(Contents(m_card), m_image);
  EXPECT_EQ(Contents(m_writes), "BOSDWRT1" + Entry(image + 2048, a));
  // Smaller than its image, or a range past its end.
  std::string error;
  File::WriteStringToFile(m_overlay, overlay(image - 512));
  EXPECT_FALSE(SDCardOverlayStorage::Open(m_card, m_overlay, &error));
  File::WriteStringToFile(m_overlay, overlay(size - 512));
  EXPECT_FALSE(SDCardOverlayStorage::Open(m_card, m_overlay, &error));
}
