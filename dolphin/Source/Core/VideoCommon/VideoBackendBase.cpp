// Copyright 2011 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "VideoCommon/VideoBackendBase.h"

#include <algorithm>
#include <cstring>
#include <fstream>
#include <memory>
#include <string>
#include <vector>

#include <fmt/format.h>

#include "Common/ChunkFile.h"
#include "Common/CommonTypes.h"
#include "Common/FileUtil.h"
#include "Common/Logging/Log.h"

#include "Core/Config/MainSettings.h"
#include "Core/ConfigManager.h"
#include "Core/Core.h"
#include "Core/CoreTiming.h"
#include "Core/DolphinAnalytics.h"
#include "Core/HW/SystemTimers.h"
#include "Core/HW/VideoInterface.h"
#include "BrawlOnline/Rollback/GameplaySession.h"
#include "Core/System.h"

// TODO: ugly
#ifdef _WIN32
#include <dxgi.h>
#include <wrl/client.h>

#include "VideoBackends/D3D/VideoBackend.h"
#include "VideoBackends/D3D12/VideoBackend.h"
#endif
#include "VideoBackends/Null/VideoBackend.h"
#ifdef HAS_OPENGL
#include "VideoBackends/OGL/VideoBackend.h"
#include "VideoBackends/Software/VideoBackend.h"
#endif
#ifdef HAS_VULKAN
#include "VideoBackends/Vulkan/VideoBackend.h"
#endif
#ifdef __APPLE__
#include "VideoBackends/Metal/VideoBackend.h"
#endif

#include "VideoCommon/AbstractGfx.h"
#include "VideoCommon/AsyncRequests.h"
#include "VideoCommon/BPStructs.h"
#include "VideoCommon/BoundingBox.h"
#include "VideoCommon/CPMemory.h"
#include "VideoCommon/CommandProcessor.h"
#include "VideoCommon/EFBInterface.h"
#include "VideoCommon/Fifo.h"
#include "VideoCommon/FrameDumper.h"
#include "VideoCommon/FramebufferManager.h"
#include "VideoCommon/GeometryShaderManager.h"
#include "VideoCommon/GraphicsModSystem/Runtime/GraphicsModManager.h"
#include "VideoCommon/OnScreenDisplay.h"
#include "VideoCommon/PixelEngine.h"
#include "VideoCommon/PixelShaderManager.h"
#include "VideoCommon/Present.h"
#include "VideoCommon/Resources/CustomResourceManager.h"
#include "VideoCommon/TMEM.h"
#include "VideoCommon/TextureCacheBase.h"
#include "VideoCommon/VertexLoaderManager.h"
#include "VideoCommon/VertexManagerBase.h"
#include "VideoCommon/VertexShaderManager.h"
#include "VideoCommon/VideoConfig.h"
#include "VideoCommon/VideoState.h"
#include "VideoCommon/Widescreen.h"
#include "VideoCommon/XFStateManager.h"

VideoBackendBase* g_video_backend = nullptr;

#ifdef _WIN32
#include <windows.h>

// Nvidia drivers >= v302 will check if the application exports a global
// variable named NvOptimusEnablement to know if it should run the app in high
// performance graphics mode or using the IGP.
// AMD drivers >= 13.35 do the same, but for the variable
// named AmdPowerXpressRequestHighPerformance instead.
extern "C" {
__declspec(dllexport) DWORD NvOptimusEnablement = 1;
__declspec(dllexport) int AmdPowerXpressRequestHighPerformance = 1;
}
#endif

std::string VideoBackendBase::BadShaderFilename(const char* shader_stage, int counter)
{
  return fmt::format("{}bad_{}_{}_{}.txt", File::GetUserPath(D_DUMP_IDX), shader_stage,
                     g_video_backend->GetConfigName(), counter);
}

// Run from the CPU thread (from VideoInterface.cpp)
void VideoBackendBase::Video_OutputXFB(u32 xfb_addr, u32 fb_width, u32 fb_stride, u32 fb_height,
                                       u64 ticks, bool present)
{
  if (!m_initialized || !g_presenter)
    return;

  auto& system = Core::System::GetInstance();
  auto& core_timing = system.GetCoreTiming();

  if (!g_ActiveConfig.bImmediateXFB)
  {
    system.GetFifo().SyncGPU(Fifo::SyncGPUReason::Swap);
    if (!present)
    {
      // A replay's seek running unseen: the last frame shown again, with the seek bar over it, so
      // the overlay keeps moving (where a swap would be in the GPU's commands, as a swap's is).
      if (Gprb::Session::RedrawUnshownFrameDue())
        AsyncRequests::GetInstance()->PushEvent([] { g_presenter->RedrawLastFrame(false); });
      return;
    }

    const TimePoint presentation_time = core_timing.GetTargetHostTime(ticks);
    AsyncRequests::GetInstance()->PushEvent([=] {
      g_presenter->ViSwap(xfb_addr, fb_width, fb_stride, fb_height, ticks, presentation_time);
    });
  }

  // Inform the Presenter of the next estimated swap time.

  auto& vi = system.GetVideoInterface();
  const s64 refresh_rate_den = vi.GetTargetRefreshRateDenominator();
  const s64 refresh_rate_num = vi.GetTargetRefreshRateNumerator();

  const auto next_swap_estimated_ticks =
      ticks + (system.GetSystemTimers().GetTicksPerSecond() * refresh_rate_den / refresh_rate_num);
  const auto next_swap_estimated_time = core_timing.GetTargetHostTime(next_swap_estimated_ticks);

  AsyncRequests::GetInstance()->PushEvent([=] {
    g_presenter->SetNextSwapEstimatedTime(next_swap_estimated_ticks, next_swap_estimated_time);
  });
}

u32 VideoBackendBase::Video_GetQueryResult(PerfQueryType type)
{
  if (!g_perf_query->ShouldEmulate())
  {
    return 0;
  }

  auto& system = Core::System::GetInstance();
  system.GetFifo().SyncGPU(Fifo::SyncGPUReason::PerfQuery);

  if (!g_perf_query->IsFlushed())
  {
    AsyncRequests::GetInstance()->PushBlockingEvent([] { g_perf_query->FlushResults(); });
  }

  return g_perf_query->GetQueryResult(type);
}

u16 VideoBackendBase::Video_GetBoundingBox(int index)
{
  DolphinAnalytics::Instance().ReportGameQuirk(GameQuirk::ReadsBoundingBox);

  if (!g_ActiveConfig.bBBoxEnable)
  {
    static bool warn_once = true;
    if (warn_once)
    {
      ERROR_LOG_FMT(VIDEO,
                    "BBox shall be used but it is disabled. Please use a gameini to enable it "
                    "for this game.");
    }
    warn_once = false;
  }
  else if (!g_backend_info.bSupportsBBox)
  {
    static bool warn_once = true;
    if (warn_once)
    {
      PanicAlertFmtT(
          "This game requires bounding box emulation to run properly but your graphics "
          "card or its drivers do not support it. As a result you will experience bugs or "
          "freezes while running this game.");
    }
    warn_once = false;
  }

  auto& system = Core::System::GetInstance();
  system.GetFifo().SyncGPU(Fifo::SyncGPUReason::BBox);

  return AsyncRequests::GetInstance()->PushBlockingEvent(
      [&] { return g_bounding_box->Get(index); });
}

#if defined(__linux__) && !defined(ANDROID)
static std::string ReadDmiField(const char* name)
{
  // A sysfs file says it holds 4096 bytes whatever it has, so File::ReadFileToString fails on it.
  std::ifstream file(std::string("/sys/class/dmi/id/") + name);
  std::string value;
  std::getline(file, value);
  while (!value.empty() && value.back() == ' ')
    value.pop_back();
  return value;
}

// The Steam Deck (LCD "Jupiter", OLED "Galileo").
static bool IsSteamDeck()
{
  static const bool is_deck = [] {
    if (ReadDmiField("sys_vendor") != "Valve")
      return false;
    const std::string product = ReadDmiField("product_name");
    return product == "Jupiter" || product == "Galileo";
  }();
  return is_deck;
}
#endif

#ifdef _WIN32
// Whether Direct3D's first GPU, the one a game is drawn on unless the player picks another, is a
// Radeon RX 9000 (RDNA 4). Asks DXGI itself rather than D3DCommon: this runs while the program's
// globals are still being made (MAIN_GFX_BACKEND's default), before D3DCommon's may exist.
static bool IsFirstGPURadeonRX9000()
{
  static const bool is_rx9000 = [] {
    const HMODULE dxgi = LoadLibraryExW(L"dxgi.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (!dxgi)
      return false;
    const auto create_factory = reinterpret_cast<decltype(&CreateDXGIFactory1)>(
        reinterpret_cast<void*>(GetProcAddress(dxgi, "CreateDXGIFactory1")));
    Microsoft::WRL::ComPtr<IDXGIFactory1> factory;
    Microsoft::WRL::ComPtr<IDXGIAdapter> adapter;
    DXGI_ADAPTER_DESC desc{};
    if (!create_factory || FAILED(create_factory(IID_PPV_ARGS(&factory))) ||
        FAILED(factory->EnumAdapters(0, &adapter)) || FAILED(adapter->GetDesc(&desc)))
    {
      return false;
    }
    // 0x7550 and up: Navi 48 (RX 9070 and 9070 XT). 0x7590 and up: Navi 44 (RX 9060 XT).
    return desc.VendorId == 0x1002 && desc.DeviceId >= 0x7550 && desc.DeviceId <= 0x759F;
  }();
  return is_rx9000;
}
#endif

static VideoBackendBase* GetDefaultVideoBackend()
{
  const auto& backends = VideoBackendBase::GetAvailableBackends();
  if (backends.empty())
    return nullptr;
#ifdef _WIN32
  // A Radeon RX 9000 starts on Vulkan unless the player picked a backend. On Direct3D, AMD's driver
  // leaves out Project+'s stage icons on the stage select (only their shadows are drawn): bug
  // reports #450, #636, #719 (set to Direct3D 12), #1107 and #1220, all on these cards, drivers
  // 32.0.32015 and 32.0.32029 among them. Players who went to Vulkan got the icons back.
  if (IsFirstGPURadeonRX9000())
  {
    const auto vulkan =
        std::ranges::find(backends, std::string("Vulkan"), &VideoBackendBase::GetConfigName);
    if (vulkan != backends.end())
      return vulkan->get();
  }
#endif
#if defined(__linux__) && !defined(ANDROID)
  // The Steam Deck starts on Vulkan unless the player picked a backend. On OpenGL (radeonsi), a
  // shader of Dolphin's read a bad address on the Deck's GPU, the kernel reset the GPU and Dolphin
  // was killed: bug report #591 (REX, Primid in the waiting room, five times in two days, Mesa
  // 25.3) and #463 (another Deck, the waiting room). Vulkan (RADV) on the same Decks had none
  // (Brawlback's Dolphin, EmissaryRecomp).
  if (IsSteamDeck())
  {
    const auto vulkan =
        std::ranges::find(backends, std::string("Vulkan"), &VideoBackendBase::GetConfigName);
    if (vulkan != backends.end())
      return vulkan->get();
  }
#endif
  return backends.front().get();
}

std::string VideoBackendBase::GetDefaultBackendConfigName()
{
  auto* default_backend = GetDefaultVideoBackend();
  return default_backend ? default_backend->GetConfigName() : "";
}

std::string VideoBackendBase::GetDefaultBackendDisplayName()
{
  auto* const default_backend = GetDefaultVideoBackend();
  return default_backend ? default_backend->GetDisplayName() : "";
}

const std::vector<std::unique_ptr<VideoBackendBase>>& VideoBackendBase::GetAvailableBackends()
{
  static auto s_available_backends = [] {
    std::vector<std::unique_ptr<VideoBackendBase>> backends;

#ifdef _WIN32
    backends.push_back(std::make_unique<DX11::VideoBackend>());
    backends.push_back(std::make_unique<DX12::VideoBackend>());
#endif
#ifdef HAS_OPENGL
    backends.push_back(std::make_unique<OGL::VideoBackend>());
#endif
#ifdef HAS_VULKAN
#ifdef __APPLE__
    // Emplace the Vulkan backend at the beginning so it takes precedence over OpenGL.
    // On macOS, we prefer Vulkan over OpenGL due to OpenGL support being deprecated by Apple.
    backends.emplace(backends.begin(), std::make_unique<Vulkan::VideoBackend>());
#else
    backends.push_back(std::make_unique<Vulkan::VideoBackend>());
#endif
#endif
#ifdef __APPLE__
    backends.emplace(backends.begin(), std::make_unique<Metal::VideoBackend>());
#endif
#ifdef HAS_OPENGL
    backends.push_back(std::make_unique<SW::VideoSoftware>());
#endif
    backends.push_back(std::make_unique<Null::VideoBackend>());

    if (!backends.empty())
      g_video_backend = backends.front().get();

    return backends;
  }();
  return s_available_backends;
}

void VideoBackendBase::ActivateBackend(const std::string& name)
{
  // If empty, set it to the default backend (expected behavior)
  if (name.empty())
    g_video_backend = GetDefaultVideoBackend();

  const auto& backends = GetAvailableBackends();
  const auto iter = std::ranges::find(backends, name, &VideoBackendBase::GetConfigName);

  if (iter == backends.end())
    return;

  g_video_backend = iter->get();
}

void VideoBackendBase::PopulateBackendInfo(const WindowSystemInfo& wsi)
{
  // If the core has been initialized, the backend info will have been populated already. Doing it
  // again would be unnecessary and could cause the UI thread to race with the GPU thread.
  if (!Core::IsUninitialized(Core::System::GetInstance()))
    return;

  g_Config.Refresh();
  // Reset backend_info so if the backend forgets to initialize something it doesn't end up using
  // a value from the previously used renderer
  g_backend_info = {};
  ActivateBackend(Config::Get(Config::MAIN_GFX_BACKEND));
  g_backend_info.DisplayName = g_video_backend->GetDisplayName();
  g_video_backend->InitBackendInfo(wsi);
  // We validate the config after initializing the backend info, as system-specific settings
  // such as anti-aliasing, or the selected adapter may be invalid, and should be checked.
  g_Config.VerifyValidity();
}

bool VideoBackendBase::ActivateDefaultBackendAfterFailure(const WindowSystemInfo& wsi)
{
  VideoBackendBase* fallback = GetDefaultVideoBackend();
  // The default itself failed (Vulkan on a Steam Deck or a Radeon RX 9000): the platform's first
  // backend (OpenGL, or Direct3D 11 on Windows).
  if (fallback == g_video_backend && !GetAvailableBackends().empty())
    fallback = GetAvailableBackends().front().get();
  if (!fallback || fallback == g_video_backend)
    return false;

  // Bug report #446 (Linux, NVIDIA + Intel laptop): Vulkan, picked in Graphics, found no devices,
  // and every game ended on a black window that closed. The setting stays as the player left it.
  WARN_LOG_FMT(CORE, "Video: {} did not start, so this game uses {}",
               g_video_backend->GetDisplayName(), fallback->GetDisplayName());
  g_video_backend = fallback;
  g_backend_info = {};
  g_backend_info.DisplayName = g_video_backend->GetDisplayName();
  g_video_backend->InitBackendInfo(wsi);
  g_Config.VerifyValidity();
  return true;
}

void VideoBackendBase::DoState(PointerWrap& p)
{
  auto& system = Core::System::GetInstance();
  if (VideoCommon_GetRollbackSplitState())
  {
    // Rollback snapshot in deterministic dual core: only the CPU thread's part, right here. The
    // video thread captures its part in command order (see VideoState.h).
    VideoCommon_DoStateRollbackCPU(p);
    return;
  }

  if (!system.IsDualCoreMode())
  {
    VideoCommon_DoState(p);
    return;
  }

  AsyncRequests::GetInstance()->PushBlockingEvent([&] { VideoCommon_DoState(p); });

  // Let the GPU thread sleep after loading the state, so we're not spinning if paused after loading
  // a state. The next GP burst will wake it up again.
  system.GetFifo().GpuMaySleep();
}

bool VideoBackendBase::InitializeShared(std::unique_ptr<AbstractGfx> gfx,
                                        std::unique_ptr<VertexManagerBase> vertex_manager,
                                        std::unique_ptr<PerfQueryBase> perf_query,
                                        std::unique_ptr<BoundingBox> bounding_box)
{
  // All hardware backends use the default EFBInterface and TextureCacheBase.
  // Only Null and Software backends override them

  return InitializeShared(std::move(gfx), std::move(vertex_manager), std::move(perf_query),
                          std::move(bounding_box), std::make_unique<HardwareEFBInterface>(),
                          std::make_unique<TextureCacheBase>());
}

bool VideoBackendBase::InitializeShared(std::unique_ptr<AbstractGfx> gfx,
                                        std::unique_ptr<VertexManagerBase> vertex_manager,
                                        std::unique_ptr<PerfQueryBase> perf_query,
                                        std::unique_ptr<BoundingBox> bounding_box,
                                        std::unique_ptr<EFBInterfaceBase> efb_interface,
                                        std::unique_ptr<TextureCacheBase> texture_cache)
{
  memset(reinterpret_cast<u8*>(&g_main_cp_state), 0, sizeof(g_main_cp_state));
  memset(reinterpret_cast<u8*>(&g_preprocess_cp_state), 0, sizeof(g_preprocess_cp_state));
  s_tex_mem.fill(0);
  VideoCommon_TmemWritten(0, TMEM_SIZE);

  // do not initialize again for the config window
  m_initialized = true;

  g_gfx = std::move(gfx);
  g_vertex_manager = std::move(vertex_manager);
  g_perf_query = std::move(perf_query);
  g_bounding_box = std::move(bounding_box);

  // Null and Software Backends supply their own derived EFBInterface and TextureCache
  g_texture_cache = std::move(texture_cache);
  g_efb_interface = std::move(efb_interface);

  g_presenter = std::make_unique<VideoCommon::Presenter>();
  g_frame_dumper = std::make_unique<FrameDumper>();
  g_framebuffer_manager = std::make_unique<FramebufferManager>();
  g_shader_cache = std::make_unique<VideoCommon::ShaderCache>();
  g_graphics_mod_manager = std::make_unique<GraphicsModManager>();
  g_widescreen = std::make_unique<WidescreenManager>();

  if (!g_vertex_manager->Initialize() || !g_shader_cache->Initialize() ||
      !g_perf_query->Initialize() || !g_presenter->Initialize() ||
      !g_framebuffer_manager->Initialize(g_ActiveConfig.iEFBScale) ||
      !g_texture_cache->Initialize() ||
      (g_backend_info.bSupportsBBox && !g_bounding_box->Initialize()) ||
      !g_graphics_mod_manager->Initialize())
  {
    PanicAlertFmtT("Failed to initialize renderer classes");
    Shutdown();
    return false;
  }

  // Which GPU draws the game, for bug reports: a laptop has two, and may take the slow one (#981).
  {
    const auto& adapters = g_backend_info.Adapters;
    const size_t adapter = static_cast<size_t>(std::max(g_Config.iAdapter, 0));
    // The GPUs it did not take (#1060: a laptop drew on its integrated GPU, the log did not say
    // whether it had a faster one).
    std::string others;
    for (size_t i = 0; i < adapters.size(); ++i)
    {
      if (i != adapter)
        others += fmt::format("{}{}", others.empty() ? "; other GPUs: " : ", ", adapters[i]);
    }
    NOTICE_LOG_FMT(CORE,
                   "Video: {} on {} (GPU {} of {}), internal resolution {}x, MSAA {}, V-Sync {}{}",
                   GetDisplayName(), adapter < adapters.size() ? adapters[adapter] : "an unnamed GPU",
                   adapter + 1, adapters.size(), g_ActiveConfig.iEFBScale,
                   static_cast<u32>(g_ActiveConfig.iMultisamples),
                   g_ActiveConfig.bVSync ? "on" : "off", others);
  }

  auto& system = Core::System::GetInstance();
  auto& command_processor = system.GetCommandProcessor();
  command_processor.Init();
  system.GetFifo().Init();
  system.GetPixelEngine().Init();
  BPInit();
  VertexLoaderManager::Init();
  system.GetVertexShaderManager().Init();
  system.GetGeometryShaderManager().Init();
  system.GetPixelShaderManager().Init();
  system.GetXFStateManager().Init();
  TMEM::Init();

  g_Config.VerifyValidity();
  UpdateActiveConfig();

  if (g_Config.bDumpTextures)
  {
    OSD::AddMessage(fmt::format("Texture Dumping is enabled. This will reduce performance."),
                    OSD::Duration::NORMAL);
  }

  g_shader_cache->InitializeShaderCache();
  system.GetCustomResourceManager().Initialize();

  return true;
}

void VideoBackendBase::ShutdownShared()
{
  auto& system = Core::System::GetInstance();
  system.GetCustomResourceManager().Shutdown();

  g_frame_dumper.reset();
  g_presenter.reset();

  if (g_shader_cache)
    g_shader_cache->Shutdown();
  if (g_texture_cache)
    g_texture_cache->Shutdown();

  g_bounding_box.reset();
  g_perf_query.reset();
  g_graphics_mod_manager.reset();
  g_texture_cache.reset();
  g_framebuffer_manager.reset();
  g_shader_cache.reset();
  g_vertex_manager.reset();
  g_efb_interface.reset();
  g_widescreen.reset();
  g_gfx.reset();

  m_initialized = false;

  VertexLoaderManager::Clear();
  system.GetFifo().Shutdown();
}
