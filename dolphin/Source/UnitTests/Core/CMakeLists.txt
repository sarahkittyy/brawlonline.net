add_dolphin_test(MMIOTest MMIOTest.cpp)
add_dolphin_test(PageFaultTest PageFaultTest.cpp)
add_dolphin_test(CoreTimingTest CoreTimingTest.cpp)
add_dolphin_test(PatchAllowlistTest PatchAllowlistTest.cpp)
add_dolphin_test(StopKeyGuardTest StopKeyGuardTest.cpp)

add_dolphin_test(DSPAcceleratorTest DSP/DSPAcceleratorTest.cpp)
add_dolphin_test(DSPAssemblyTest
  DSP/DSPAssemblyTest.cpp
  DSP/DSPTestBinary.cpp
  DSP/DSPTestText.cpp
  DSP/HermesBinary.cpp
  DSP/HermesText.cpp
)

add_dolphin_test(ESFormatsTest IOS/ES/FormatsTest.cpp)

add_dolphin_test(FileSystemTest IOS/FS/FileSystemTest.cpp)

add_dolphin_test(SDCardOverlayTest IOS/SDCardOverlayTest.cpp)

add_dolphin_test(SkylandersTest IOS/USB/SkylandersTest.cpp)

if(_M_X86_64)
  add_dolphin_test(PowerPCTest
    PowerPC/DivUtilsTest.cpp
    PowerPC/PageTableHostMappingTest.cpp
    PowerPC/Jit64Common/BackPatchTableTest.cpp
    PowerPC/Jit64Common/ConvertDoubleToSingle.cpp
    PowerPC/Jit64Common/DeepOptsTest.cpp
    PowerPC/Jit64Common/Fres.cpp
    PowerPC/Jit64Common/FPRF.cpp
    PowerPC/Jit64Common/Frsqrte.cpp
    PowerPC/Jit64Common/MaddExactProduct.cpp
    PowerPC/Jit64Common/MaddTieFastPath.cpp
    PowerPC/Jit64Common/PsMaddEft.cpp
  )
elseif(_M_ARM_64)
  add_dolphin_test(PowerPCTest
    PowerPC/DivUtilsTest.cpp
    PowerPC/PageTableHostMappingTest.cpp
    PowerPC/JitArm64/ConvertSingleDouble.cpp
    PowerPC/JitArm64/FPRF.cpp
    PowerPC/JitArm64/Fres.cpp
    PowerPC/JitArm64/Frsqrte.cpp
    PowerPC/JitArm64/MovI2R.cpp
  )
else()
  add_dolphin_test(PowerPCTest
    PowerPC/DivUtilsTest.cpp
    PowerPC/PageTableHostMappingTest.cpp
  )
endif()

target_sources(PowerPCTest PRIVATE
  PowerPC/TestValues.h
  StubJit.h
)

add_dolphin_test(InputEquivalenceTest Rollback/InputEquivalenceTest.cpp)

# What the other player's machine sends to the gameplay session (Core/Rollback/PeerData) and
# GekkoNet's packet handling against malformed and hostile packets.
add_dolphin_test(OnlineSecurityTest
  Rollback/PeerDataTest.cpp
  Rollback/GekkoNetFuzzTest.cpp
)
target_include_directories(OnlineSecurityTest PRIVATE
  ${CMAKE_SOURCE_DIR}/Source/Core/Core/Brawlback/include/gekkonet/GekkoLib/include
  ${CMAKE_SOURCE_DIR}/Source/Core/Core/Brawlback/include/gekkonet/GekkoLib/include/private
  ${CMAKE_SOURCE_DIR}/Source/Core/Core/Brawlback/include/gekkonet/GekkoLib/thirdparty
)
target_compile_definitions(OnlineSecurityTest PRIVATE GEKKONET_STATIC GEKKONET_NO_ASIO)

# Input suggestions in GekkoNet's input buffer (Core/Rollback/InputSuggest).
add_dolphin_test(InputSuggestTest Rollback/InputSuggestTest.cpp)
target_include_directories(InputSuggestTest PRIVATE
  ${CMAKE_SOURCE_DIR}/Source/Core/Core/Brawlback/include/gekkonet/GekkoLib/include
  ${CMAKE_SOURCE_DIR}/Source/Core/Core/Brawlback/include/gekkonet/GekkoLib/include/private
)
target_compile_definitions(InputSuggestTest PRIVATE GEKKONET_STATIC GEKKONET_NO_ASIO)

# The SD card of a whole-machine session (Core/Rollback/MachineSDCard): the throwaway layer and its
# rollback, a joiner on the session's card, and hostile manifests, requests and chunks.
add_dolphin_test(MachineSDCardTest MachineSDCardTest.cpp)
# The GameCube memory card of a whole-machine session: the same state on every machine (bug report
# #128), written back by the host only, to its own files.
add_dolphin_test(GCMemcardDirectoryTest GCMemcardDirectoryTest.cpp)
# A network session's reads of the local controllers (Gprb::ReadHostPad, bug report #70).
add_dolphin_test(HostPadReadTest Rollback/HostPadReadTest.cpp)
# A Wii controller's buttons, sticks and triggers as the game makes them (Gprb::WiiDecodePadSlot).
add_dolphin_test(WiiPadDecodeTest Rollback/WiiPadDecodeTest.cpp)
# A GameCube's ARAM in whole-machine rollback snapshots, outside the savestate (bug report #135).
add_dolphin_test(ARAMSnapshotTest Rollback/ARAMSnapshotTest.cpp)
# The change CRC's batched feed (whole-machine snapshot saves, GitHub issue #14): the serial CRC.
add_dolphin_test(ChangeCRCTest Rollback/ChangeCRCTest.cpp)
# Changed-only whole-machine snapshots (Core/Rollback/KeptGranules.h): the copy jobs' kept granules
# put together in scan order.
add_dolphin_test(KeptGranulesTest Rollback/KeptGranulesTest.cpp)
# A whole-machine load's TMEM, copied back by the pages written since the snapshot
# (Core/Rollback/WrittenPages.h).
add_dolphin_test(WrittenPagesTest Rollback/WrittenPagesTest.cpp)
# What a whole-machine session's JIT compiled each block from, journaled for rollbacks
# (PowerPC::JitCodeRecord, Core/PowerPC/PPCCache.h).
add_dolphin_test(JitCodeRecordTest Rollback/JitCodeRecordTest.cpp)
# The present hold's offset from the recent frames' arrivals, stalls left out (Core/Rollback/
# PresentStats.h, bug report #314).
add_dolphin_test(PresentHoldTest Rollback/PresentHoldTest.cpp)
# The rollback job pool (Core/Rollback/job.h) stopped and started again (GitHub issue #3).
add_dolphin_test(JobPoolTest Rollback/JobPoolTest.cpp)
# A room's codes as the launcher gives them (Machine::ParseCodes, docs/design/room-codes.md).
add_dolphin_test(MachineCodesTest Rollback/MachineCodesTest.cpp)
# Replay files (Core/Rollback/ReplayFile): round trip, cut and damaged files, hostile sizes.
add_dolphin_test(ReplayFileTest Rollback/ReplayFileTest.cpp)
# An offline game's match setup in its replay (Core/Rollback/OfflineMatch).
add_dolphin_test(OfflineMatchTest Rollback/OfflineMatchTest.cpp)
# What a gameplay rollback must not put back beside the region set's ranges (GameplayRollback).
add_dolphin_test(RegionSetTest Rollback/RegionSetTest.cpp)
# Spectating: the uploader's pacing, backoff and roles (Core/Online/Spectate).
add_dolphin_test(SpectateTest Online/SpectateTest.cpp)
# The skins two players both have (Core/Online/Skins).
add_dolphin_test(SkinsTest Online/SkinsTest.cpp)
# 3-4 player matches: teams and who picks the next stage (Core/Online/GameSetup).
add_dolphin_test(NPlayerSetupTest Online/NPlayerSetupTest.cpp)
# The online connection's game-alive while the game runs (Core/Online/GameAlive).
add_dolphin_test(GameAliveTest Online/GameAliveTest.cpp)
# The input display's view of the game's pads (Core/Online/InputView).
add_dolphin_test(InputViewTest Online/InputViewTest.cpp)
# Rooms: the mm server's room messages, validated before they reach the game (Core/Online/RoomMessages).
add_dolphin_test(RoomMessagesTest Online/RoomMessagesTest.cpp)
# Watching the room's game: the watch channel's packets into a live replay (BrawlOnline/Online/RoomWatch).
add_dolphin_test(RoomWatchTest Online/RoomWatchTest.cpp)
# A match's sockets mark what they send as voice, checked on the wire (Core/Online/MatchQoS).
add_dolphin_test(MatchQoSTest Online/MatchQoSTest.cpp)
# Match rules: get-ticket-resp's `rules`, checked before they reach the game (Core/Online/MatchRules).
add_dolphin_test(MatchRulesTest Online/MatchRulesTest.cpp)
add_dolphin_test(GameBuildTest Online/GameBuildTest.cpp)
add_dolphin_test(SpecialAssetsTest Online/SpecialAssetsTest.cpp)
# Who sends first when a P2P connect is tried again (BrawlOnline/Online/ConnectOrder).
add_dolphin_test(ConnectOrderTest Online/ConnectOrderTest.cpp)

# Opening our router for a peer's block of ports (BrawlOnline/Online/PortBlock).
add_dolphin_test(PortBlockTest Online/PortBlockTest.cpp)
# The matchmaking server's address while DNS fails (BrawlOnline/Online/ServerAddress).
add_dolphin_test(ServerAddressTest Online/ServerAddressTest.cpp)
# "Manual Port Forward": whether the port is open from the outside (BrawlOnline/Online/PortCheck).
add_dolphin_test(PortCheckTest Online/PortCheckTest.cpp)
# The adapter chosen in the launcher (BrawlOnline/Online/ChosenAdapter).
add_dolphin_test(ChosenAdapterTest Online/ChosenAdapterTest.cpp)
# Sets: the stage steps of a set's format (Core/Online/SetFormat).
add_dolphin_test(SetFormatTest Online/SetFormatTest.cpp)
# Chat: the text cleaner, the crypto, and the chat state against hostile messages (Core/Online/Chat*),
# spectator chat's file from the launcher (Core/Online/SpectatorChat) and quick chat (Online/QuickChat).
add_dolphin_test(ChatTest
  Online/ChatTextTest.cpp
  Online/ChatCryptoTest.cpp
  Online/ChatTest.cpp
  Online/SpectatorChatTest.cpp
  Online/QuickChatTest.cpp
)
if(MSVC)
  # zpp_bits (GekkoNet's serializer) trips /W4 warnings; GekkoNet's own sources do the same.
  set_source_files_properties(Rollback/GekkoNetFuzzTest.cpp
    PROPERTIES COMPILE_FLAGS "/WX- /wd4018 /wd4189 /wd4244 /wd4267 /wd4389")
endif()
