// Copyright 2026 Brawl Online
// SPDX-License-Identifier: GPL-2.0-or-later

// The standalone core on Android (EmissaryRecomp's app): a stand-in for Dolphin's
// Source/Android/jni/AndroidCommon/AndroidCommon.h, which Common's FileUtil and IOFile include on
// Android for Storage Access Framework paths (content:// URIs). Dolphin's Android app resolves those
// through its Java side; the recomp's app hands the runtime plain file paths only (its own storage),
// so no path is content and the content operations all fail.

#pragma once

#include <ios>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#include <jni.h>

inline bool IsPathAndroidContent(std::string_view)
{
  return false;
}

inline std::string OpenModeToAndroid(std::string mode)
{
  return mode;
}

inline std::string OpenModeToAndroid(std::ios_base::openmode)
{
  return {};
}

inline int OpenAndroidContent(std::string_view, std::string_view)
{
  return -1;
}

inline bool DeleteAndroidContent(std::string_view)
{
  return false;
}

// Dolphin's convention: -1 when the content doesn't exist, -2 for a directory, else the size.
inline jlong GetAndroidContentSizeAndIsDirectory(std::string_view)
{
  return -1;
}

inline std::string GetAndroidContentDisplayName(std::string_view)
{
  return {};
}

inline std::vector<std::string> GetAndroidContentChildNames(std::string_view)
{
  return {};
}

inline std::vector<std::string> DoFileSearchAndroidContent(std::string_view,
                                                           std::span<const std::string_view>, bool)
{
  return {};
}
