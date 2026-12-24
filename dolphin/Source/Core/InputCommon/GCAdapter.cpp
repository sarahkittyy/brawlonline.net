// Copyright 2014 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "InputCommon/GCAdapter.h"

#ifndef ANDROID
#define GCADAPTER_USE_LIBUSB_IMPLEMENTATION true
#define GCADAPTER_USE_ANDROID_IMPLEMENTATION false
#else
#define GCADAPTER_USE_LIBUSB_IMPLEMENTATION false
#define GCADAPTER_USE_ANDROID_IMPLEMENTATION true
#endif

#include <array>
#include <chrono>
#include <cstdlib>
#include <mutex>
#include <optional>
#include <string>
#include <utility>

using namespace std::chrono_literals;

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
#include <libusb.h>
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
#include <jni.h>
#endif

#include <fmt/format.h>

#include "Common/BitUtils.h"
#include "Common/Config/Config.h"
#include "Common/Event.h"
#include "Common/Flag.h"
#include "Common/Logging/Log.h"
#include "Common/Thread.h"
#include "Common/TimedHistory.h"
#include "Core/Config/MainSettings.h"
#include "Core/Core.h"
#include "Core/CoreTiming.h"
#include "Core/HW/SI/SI.h"
#include "Core/HW/SI/SI_Device.h"
#include "Core/HW/SystemTimers.h"
#include "Core/System.h"
#include "InputCommon/GCPadStatus.h"

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
#include "Common/ScopeGuard.h"
#include "Core/LibusbUtils.h"
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
#include "jni/AndroidCommon/IDCache.h"
#endif

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
#if defined(LIBUSB_API_VERSION)
#define LIBUSB_API_VERSION_EXIST 1
#else
#define LIBUSB_API_VERSION_EXIST 0
#endif

#define LIBUSB_API_VERSION_ATLEAST(v) (LIBUSB_API_VERSION_EXIST && LIBUSB_API_VERSION >= (v))
#define LIBUSB_API_HAS_HOTPLUG LIBUSB_API_VERSION_ATLEAST(0x01000102)
#endif

namespace GCAdapter
{
#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION

constexpr unsigned int USB_TIMEOUT_MS = 100;

static bool CheckDeviceAccess(libusb_device* device);
static void AddGCAdapter(libusb_device* device);
static void ResetRumbleLockNeeded();
#endif

static void Reset();
static void Setup();
static void ProcessInputPayload(const u8* data, std::size_t size);
static void ProcessInputPayloadAt(const u8* data, std::size_t size, Clock::time_point now);
static void ReadThreadFunc();
static void WriteThreadFunc();

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
enum class AdapterStatus
{
  NotDetected,
  Detected,
  Error,
};

static std::atomic<AdapterStatus> s_status = AdapterStatus::NotDetected;
static std::atomic<libusb_error> s_adapter_error = LIBUSB_SUCCESS;
static libusb_device_handle* s_handle = nullptr;
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
// Java classes
static jclass s_adapter_class;

static bool s_detected = false;
static int s_fd = 0;
#endif

enum class ControllerType : u8
{
  None = 0,
  Wired = 1,
  Wireless = 2,
};

static std::array<u8, SerialInterface::MAX_SI_CHANNELS> s_controller_rumble;

constexpr size_t CONTROLLER_INPUT_PAYLOAD_EXPECTED_SIZE = 37;
#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
constexpr size_t CONTROLLER_OUTPUT_INIT_PAYLOAD_SIZE = 1;
#endif
constexpr size_t CONTROLLER_OUTPUT_RUMBLE_PAYLOAD_SIZE = 5;

struct PortState
{
  GCPadStatus origin = {};
  GCPadStatus status = {};

  ControllerType controller_type = ControllerType::None;
  bool is_new_connection = false;
  // Since when the port's controller has read as still starting up (IsStartingUp), not yet taken
  // as connected.
  std::optional<Clock::time_point> starting_since;
  // ResetDeviceType dropped a connected controller so that its origin is read again (the emulated
  // controller was made anew: at boot, a controller setting changed): the next state is no
  // reconnection of the adapter's controller.
  bool origin_reread = false;
  // When the port's controller last went away (none in it since): QuickReturnOrigin.
  std::optional<Clock::time_point> gone_at;
};

// Only access with s_mutex held!
static std::array<PortState, SerialInterface::MAX_SI_CHANNELS> s_port_states;

// Each port's states as the read thread got them, with the host time of each payload, for
// InputAt (s_read_mutex). 128 payloads: 128 ms at the adapter's fastest rate, 1 s at its stock
// 125 Hz.
constexpr std::size_t PORT_HISTORY_SIZE = 128;
static std::array<Common::TimedHistory<GCPadStatus, PORT_HISTORY_SIZE>,
                  SerialInterface::MAX_SI_CHANNELS>
    s_port_history;

static std::array<u8, CONTROLLER_OUTPUT_RUMBLE_PAYLOAD_SIZE> s_controller_write_payload;
static std::atomic<int> s_controller_write_payload_size{0};

static std::thread s_read_adapter_thread;
static Common::Flag s_read_adapter_thread_running;
static std::thread s_write_adapter_thread;
static Common::Flag s_write_adapter_thread_running;
static Common::Event s_write_happened;

static std::mutex s_init_mutex;
static std::mutex s_read_mutex;
#if GCADAPTER_USE_ANDROID_IMPLEMENTATION
static std::mutex s_write_mutex;
#endif

static std::thread s_adapter_detect_thread;
static Common::Flag s_adapter_detect_thread_running;

static Common::Event s_hotplug_event;
// SetLetGo: another program may have the adapter now.
static std::atomic<bool> s_let_go = false;

static Common::Flag s_read_thread_has_init;
static Common::Flag s_adapter_reads_failing;

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
static std::function<void(void)> s_detect_callback;

#if defined(__FreeBSD__) && __FreeBSD__ >= 11
static bool s_libusb_hotplug_enabled = true;
#else
static bool s_libusb_hotplug_enabled = false;
#endif
#if LIBUSB_API_HAS_HOTPLUG
static libusb_hotplug_callback_handle s_hotplug_handle;
#endif

static std::unique_ptr<LibusbUtils::Context> s_libusb_context;

static u8 s_endpoint_in = 0;
static u8 s_endpoint_out = 0;

// The last line CheckDeviceAccess logged for an adapter it could not open. The scan thread tries
// again every 500 ms, so a failure is logged once until its step, error or address changes, and a
// success after it is logged again (bug report #819: the log said "Found GC Adapter" 228 times in
// two minutes and never why the adapter was not opened). Touched under s_init_mutex only.
static std::string s_last_open_failure;
#endif

static u64 s_last_init = 0;

static std::optional<Config::ConfigChangedCallbackID> s_config_callback_id = std::nullopt;

static std::atomic_bool s_is_adapter_wanted = false;
static std::array<std::atomic_bool, SerialInterface::MAX_SI_CHANNELS> s_config_rumble_enabled{};

static std::atomic<double> s_adapter_poll_rate{};
static std::atomic<ReportHook> s_report_hook{nullptr};
static u64 s_consecutive_slow_transfers = 0;

static void ReadThreadFunc()
{
  Common::SetCurrentThreadName("GCAdapter Read Thread");
  NOTICE_LOG_FMT(CONTROLLERINTERFACE, "GCAdapter read thread started");

#if GCADAPTER_USE_ANDROID_IMPLEMENTATION
  bool first_read = true;
  JNIEnv* const env = IDCache::GetEnvForThread();

  const jfieldID payload_field = env->GetStaticFieldID(s_adapter_class, "controllerPayload", "[B");
  jobject payload_object = env->GetStaticObjectField(s_adapter_class, payload_field);
  auto* const java_controller_payload = reinterpret_cast<jbyteArray*>(&payload_object);

  // Get function pointers
  const jmethodID getfd_func = env->GetStaticMethodID(s_adapter_class, "getFd", "()I");
  const jmethodID input_func = env->GetStaticMethodID(s_adapter_class, "input", "()I");
  const jmethodID openadapter_func = env->GetStaticMethodID(s_adapter_class, "openAdapter", "()Z");

  const bool connected = env->CallStaticBooleanMethod(s_adapter_class, openadapter_func);

  if (!connected)
  {
    s_fd = 0;
    s_detected = false;

    NOTICE_LOG_FMT(CONTROLLERINTERFACE, "GC Adapter failed to open!");
    return;
  }
#endif

  s_write_adapter_thread_running.Set(true);
  s_write_adapter_thread = std::thread(WriteThreadFunc);

  std::chrono::steady_clock::time_point last_successful_read_time =
      std::chrono::steady_clock::now();
  s_adapter_reads_failing.Clear();
  s_read_thread_has_init.Set();

  // Reset rumble once on initial reading
  ResetRumble();

  // Measure poll rate for display in UI.
  constexpr int POLL_RATE_MEASUREMENT_SAMPLE_COUNT = 50;
  auto poll_rate_measurement_start_time = Clock::now();
  int poll_rate_measurement_count = 0;

  bool last_read_failed = false;

  while (s_read_adapter_thread_running.IsSet() && !s_adapter_reads_failing.IsSet())
  {
#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
    std::array<u8, CONTROLLER_INPUT_PAYLOAD_EXPECTED_SIZE> input_buffer;

    int payload_size = 0;
    std::chrono::high_resolution_clock::time_point start =
        std::chrono::high_resolution_clock::now();
    int transfer_return_code =
        libusb_interrupt_transfer(s_handle, s_endpoint_in, input_buffer.data(),
                                  int(input_buffer.size()), &payload_size, USB_TIMEOUT_MS);
    std::chrono::high_resolution_clock::time_point end = std::chrono::high_resolution_clock::now();

    double elapsed_ms =
        std::chrono::duration_cast<std::chrono::nanoseconds>(end - start).count() / 1000000.0;

    if (elapsed_ms > 15.0)
    {
      s_consecutive_slow_transfers++;
    }
    else
    {
      s_consecutive_slow_transfers = 0;
    }

    if (transfer_return_code == LIBUSB_SUCCESS)
    {
      ProcessInputPayload(input_buffer.data(), payload_size);
      last_successful_read_time = std::chrono::steady_clock::now();
      last_read_failed = false;
    }
    else
    {
      if (last_read_failed)
      {
        INFO_LOG_FMT(CONTROLLERINTERFACE, "Read: libusb_interrupt_transfer failed: {}",
                     LibusbUtils::ErrorWrap(transfer_return_code));

        // Prevents busy-looping when transfers return instantly e.g. on disconnect
        Common::SleepCurrentThread(1);
      }
      else
      {
        ERROR_LOG_FMT(CONTROLLERINTERFACE, "Read: libusb_interrupt_transfer newly failed: {}",
                      LibusbUtils::ErrorWrap(transfer_return_code));
      }
      last_read_failed = true;

      if (std::chrono::steady_clock::now() - last_successful_read_time > 500ms)
      {
        // The adapter's own comings and goings are in the Brawlback log type that players' logs
        // have (CONTROLLERINTERFACE is off there): after one, the ports' controllers read as
        // connected anew (bug report #623).
        NOTICE_LOG_FMT(BRAWLBACK, "GC adapter: its USB reads failed for 500 ms; reopening it");
        s_adapter_reads_failing.Set();
      }
    }

#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
    const int payload_size = env->CallStaticIntMethod(s_adapter_class, input_func);
    jbyte* const java_data = env->GetByteArrayElements(*java_controller_payload, nullptr);

    ProcessInputPayload(reinterpret_cast<const u8*>(java_data), payload_size);

    env->ReleaseByteArrayElements(*java_controller_payload, java_data, 0);

    if (first_read)
    {
      first_read = false;
      s_fd = env->CallStaticIntMethod(s_adapter_class, getfd_func);
    }
#endif

    // Update poll rate measurement.
    if (++poll_rate_measurement_count == POLL_RATE_MEASUREMENT_SAMPLE_COUNT)
    {
      const auto now = Clock::now();

      const auto poll_rate =
          POLL_RATE_MEASUREMENT_SAMPLE_COUNT / DT_s(now - poll_rate_measurement_start_time).count();
      s_adapter_poll_rate.store(poll_rate, std::memory_order_relaxed);

      poll_rate_measurement_start_time = now;
      poll_rate_measurement_count = 0;
    }
  }

  // Terminate the write thread on leaving
  if (s_write_adapter_thread_running.TestAndClear())
  {
    s_controller_write_payload_size.store(0);
    // Kick the waiting event
    s_write_happened.Set();
    s_write_adapter_thread.join();
  }

#if GCADAPTER_USE_ANDROID_IMPLEMENTATION
  s_fd = 0;
  s_detected = false;
#endif

  s_adapter_poll_rate.store(0.0, std::memory_order_relaxed);

  NOTICE_LOG_FMT(CONTROLLERINTERFACE, "GCAdapter read thread stopped");
}

static void WriteThreadFunc()
{
  Common::SetCurrentThreadName("GCAdapter Write Thread");
  NOTICE_LOG_FMT(CONTROLLERINTERFACE, "GCAdapter write thread started");

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  int size = 0;
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
  JNIEnv* const env = IDCache::GetEnvForThread();
  const jmethodID output_func = env->GetStaticMethodID(s_adapter_class, "output", "([B)I");
#endif

  while (s_write_adapter_thread_running.IsSet())
  {
    s_write_happened.Wait();

    const int write_size = s_controller_write_payload_size.load();
    if (write_size)
    {
#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
      const int error =
          libusb_interrupt_transfer(s_handle, s_endpoint_out, s_controller_write_payload.data(),
                                    write_size, &size, USB_TIMEOUT_MS);
      if (error != LIBUSB_SUCCESS)
      {
        ERROR_LOG_FMT(CONTROLLERINTERFACE, "Write: libusb_interrupt_transfer failed: {}",
                      LibusbUtils::ErrorWrap(error));
      }
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
      const jbyteArray jrumble_array = env->NewByteArray(CONTROLLER_OUTPUT_RUMBLE_PAYLOAD_SIZE);
      jbyte* const jrumble = env->GetByteArrayElements(jrumble_array, nullptr);

      {
        std::lock_guard lk(s_write_mutex);
        memcpy(jrumble, s_controller_write_payload.data(), write_size);
      }

      env->ReleaseByteArrayElements(jrumble_array, jrumble, 0);
      env->CallStaticIntMethod(s_adapter_class, output_func, jrumble_array);
#endif
    }

    Common::YieldCPU();
  }

  NOTICE_LOG_FMT(CONTROLLERINTERFACE, "GCAdapter write thread stopped");
}

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
#if LIBUSB_API_HAS_HOTPLUG
static int HotplugCallback(libusb_context* ctx, libusb_device* dev, libusb_hotplug_event event,
                           void* user_data)
{
  if (event == LIBUSB_HOTPLUG_EVENT_DEVICE_ARRIVED)
  {
    if (s_handle == nullptr)
      s_hotplug_event.Set();
  }
  else if (event == LIBUSB_HOTPLUG_EVENT_DEVICE_LEFT)
  {
    if (s_handle != nullptr && libusb_get_device(s_handle) == dev)
      Reset();

    // Reset a potential error status now that the adapter is unplugged
    if (s_status == AdapterStatus::Error)
    {
      s_status = AdapterStatus::NotDetected;
      if (s_detect_callback != nullptr)
        s_detect_callback();
    }
  }
  return 0;
}
#endif
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
extern "C" {

JNIEXPORT void JNICALL
Java_org_dolphinemu_dolphinemu_utils_GCAdapter_onAdapterConnected(JNIEnv* env, jclass)
{
  INFO_LOG_FMT(CONTROLLERINTERFACE, "GC adapter connected");
  if (!s_detected)
    s_hotplug_event.Set();
}

JNIEXPORT void JNICALL
Java_org_dolphinemu_dolphinemu_utils_GCAdapter_onAdapterDisconnected(JNIEnv* env, jclass)
{
  INFO_LOG_FMT(CONTROLLERINTERFACE, "GC adapter disconnected");
  if (s_detected)
    Reset();
}
}
#endif

static void ScanThreadFunc()
{
  Common::SetCurrentThreadName("GC Adapter Scanning Thread");
  NOTICE_LOG_FMT(CONTROLLERINTERFACE, "GC Adapter scanning thread started");

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
#if LIBUSB_API_HAS_HOTPLUG
#ifndef __FreeBSD__
  s_libusb_hotplug_enabled = libusb_has_capability(LIBUSB_CAP_HAS_HOTPLUG) != 0;
  // As of v1.0.23-rc1 (2026/02) libusb has hotplug event capability on Linux & MacOS, but not on
  // Windows
#endif
  if (s_libusb_hotplug_enabled)
  {
    const int error = libusb_hotplug_register_callback(
        *s_libusb_context,
        (libusb_hotplug_event)(LIBUSB_HOTPLUG_EVENT_DEVICE_ARRIVED |
                               LIBUSB_HOTPLUG_EVENT_DEVICE_LEFT),
        LIBUSB_HOTPLUG_ENUMERATE, 0x057e, 0x0337, LIBUSB_HOTPLUG_MATCH_ANY, HotplugCallback,
        nullptr, &s_hotplug_handle);
    if (error == LIBUSB_SUCCESS)
    {
      NOTICE_LOG_FMT(CONTROLLERINTERFACE, "Using libUSB hotplug detection");
    }
    else
    {
      s_libusb_hotplug_enabled = false;
      ERROR_LOG_FMT(CONTROLLERINTERFACE, "Failed to add libUSB hotplug detection callback: {}",
                    LibusbUtils::ErrorWrap(error));
    }
  }
#endif

  while (s_adapter_detect_thread_running.IsSet())
  {
    if (s_let_go.load())
    {
      if (s_handle != nullptr)
        Reset();
    }
    else if (s_handle == nullptr)
    {
      std::lock_guard lk(s_init_mutex);
      Setup();
    }

    // (Without hotplug the event comes from SetLetGo and StopScanThread alone.)
    s_hotplug_event.WaitFor(s_libusb_hotplug_enabled ? 1000ms : 500ms);

    if (s_read_thread_has_init.IsSet() && s_adapter_reads_failing.IsSet())
      Reset();
  }
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
  JNIEnv* const env = IDCache::GetEnvForThread();

  const jmethodID enable_hotplug_callback_func =
      env->GetStaticMethodID(s_adapter_class, "enableHotplugCallback", "()V");
  env->CallStaticVoidMethod(s_adapter_class, enable_hotplug_callback_func);

  const jmethodID is_usb_device_available_func =
      env->GetStaticMethodID(s_adapter_class, "isUsbDeviceAvailable", "()Z");

  while (s_adapter_detect_thread_running.IsSet())
  {
    if (!s_detected && s_is_adapter_wanted.load(std::memory_order_relaxed) &&
        env->CallStaticBooleanMethod(s_adapter_class, is_usb_device_available_func))
    {
      std::lock_guard lk(s_init_mutex);
      Setup();
    }

    s_hotplug_event.Wait();
  }
#endif

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
#if LIBUSB_API_HAS_HOTPLUG
  if (s_libusb_hotplug_enabled)
    libusb_hotplug_deregister_callback(*s_libusb_context, s_hotplug_handle);
#endif
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
  const jmethodID disable_hotplug_callback_func =
      env->GetStaticMethodID(s_adapter_class, "disableHotplugCallback", "()V");
  env->CallStaticVoidMethod(s_adapter_class, disable_hotplug_callback_func);
#endif

  NOTICE_LOG_FMT(CONTROLLERINTERFACE, "GC Adapter scanning thread stopped");
}

void SetAdapterCallback(std::function<void(void)> func)
{
#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  s_detect_callback = std::move(func);
#endif
}

void SetLetGo(bool let_go)
{
  if (s_let_go.exchange(let_go) != let_go)
    s_hotplug_event.Set();
}

static void StartScanThread()
{
  if (s_adapter_detect_thread_running.IsSet())
    return;
#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  if (!s_libusb_context->IsValid())
    return;
#endif
  s_adapter_detect_thread_running.Set(true);
  s_adapter_detect_thread = std::thread(ScanThreadFunc);
}

static void StopScanThread()
{
  if (s_adapter_detect_thread_running.TestAndClear())
  {
    s_hotplug_event.Set();
    s_adapter_detect_thread.join();
  }
}

static void RefreshConfig()
{
  bool is_adapter_wanted = false;

  for (int i = 0; i < SerialInterface::MAX_SI_CHANNELS; ++i)
  {
    // The player's own setting counts too: a rollback session's config layer makes every port a
    // standard controller and reads the adapter itself (Machine::CaptureLocalInput).
    is_adapter_wanted |= Config::Get(Config::GetInfoForSIDevice(i)) ==
                             SerialInterface::SIDevices::SIDEVICE_WIIU_ADAPTER ||
                         Config::GetBase(Config::GetInfoForSIDevice(i)) ==
                             SerialInterface::SIDevices::SIDEVICE_WIIU_ADAPTER;
    s_config_rumble_enabled[i].store(Config::Get(Config::GetInfoForAdapterRumble(i)),
                                     std::memory_order_relaxed);
  }

  s_is_adapter_wanted.store(is_adapter_wanted, std::memory_order_relaxed);

  if (is_adapter_wanted)
    StartScanThread();
  else
    StopScanThread();
}

void Init()
{
#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  if (s_handle != nullptr)
    return;

  s_libusb_context = std::make_unique<LibusbUtils::Context>();
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
  if (s_fd)
    return;
#endif

  auto& system = Core::System::GetInstance();
  if (const Core::State state = Core::GetState(system);
      state != Core::State::Uninitialized && state != Core::State::Starting)
  {
    auto& core_timing = system.GetCoreTiming();
    if ((core_timing.GetTicks() - s_last_init) < system.GetSystemTimers().GetTicksPerSecond())
      return;

    s_last_init = core_timing.GetTicks();
  }

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  s_status = AdapterStatus::NotDetected;
  s_adapter_error = LIBUSB_SUCCESS;
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
  JNIEnv* const env = IDCache::GetEnvForThread();

  const jclass adapter_class = env->FindClass("org/dolphinemu/dolphinemu/utils/GCAdapter");
  s_adapter_class = reinterpret_cast<jclass>(env->NewGlobalRef(adapter_class));
#endif

  if (!s_config_callback_id)
    s_config_callback_id = Config::AddConfigChangedCallback(RefreshConfig);
  RefreshConfig();
}

static void Setup()
{
#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  const AdapterStatus prev_status = s_status;

  // Reset the error status in case the adapter gets unplugged
  if (s_status == AdapterStatus::Error)
    s_status = AdapterStatus::NotDetected;

  s_port_states.fill({});
  s_controller_rumble.fill(0);

  const int ret = s_libusb_context->GetDeviceList([](libusb_device* device) {
    if (CheckDeviceAccess(device))
    {
      // Only connect to a single adapter in case the user has multiple connected
      AddGCAdapter(device);
      return false;
    }
    return true;
  });
  if (ret != LIBUSB_SUCCESS)
    WARN_LOG_FMT(CONTROLLERINTERFACE, "Failed to get device list: {}", LibusbUtils::ErrorWrap(ret));

  if (s_status != AdapterStatus::Detected && prev_status != s_status &&
      s_detect_callback != nullptr)
    s_detect_callback();
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
  s_fd = 0;
  s_detected = true;

  // Make sure the thread isn't in the middle of shutting down while starting a new one
  if (s_read_adapter_thread_running.TestAndClear())
    s_read_adapter_thread.join();

  s_read_adapter_thread_running.Set(true);
  s_read_adapter_thread = std::thread(ReadThreadFunc);
#endif
}

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
static bool CheckDeviceAccess(libusb_device* device)
{
  libusb_device_descriptor desc;
  int ret = libusb_get_device_descriptor(device, &desc);
  if (ret != LIBUSB_SUCCESS)
  {
    // could not acquire the descriptor, no point in trying to use it.
    ERROR_LOG_FMT(CONTROLLERINTERFACE, "libusb_get_device_descriptor failed: {}",
                  LibusbUtils::ErrorWrap(ret));
    return false;
  }

  if (desc.idVendor != 0x057e || desc.idProduct != 0x0337)
  {
    // This isn’t the device we are looking for.
    return false;
  }

  const u8 bus = libusb_get_bus_number(device);
  const u8 port = libusb_get_device_address(device);

  const std::string found = fmt::format("Found GC Adapter [Bus:{:03d}, Address:{:03d}, VID:"
                                        "{:04X}, PID:{:04X}]",
                                        bus, port, desc.idVendor, desc.idProduct);
  // What failed, for the log: once per step, error and address (s_last_open_failure).
  const char* failed_step = nullptr;

  // In case of failure, capture the libusb error code into the adapter status
  Common::ScopeGuard status_guard([&ret, &found, &failed_step] {
    s_adapter_error = static_cast<libusb_error>(ret);
    s_status = AdapterStatus::Error;
    if (!failed_step)
      return;
    std::string line = fmt::format("{}, but {} failed: {}", found, failed_step,
                                   LibusbUtils::ErrorWrap(ret));
    switch (ret)
    {
    case LIBUSB_ERROR_ACCESS:
    case LIBUSB_ERROR_BUSY:
#ifdef __linux__
      line += " (no permission to open it, or another program has it)";
#else
      line += " (another program has it open)";
#endif
      break;
    case LIBUSB_ERROR_NOT_SUPPORTED:
#ifdef _WIN32
      line += " (Windows has no WinUSB driver for it)";
#endif
      break;
    default:
      break;
    }
    if (line != s_last_open_failure)
    {
      NOTICE_LOG_FMT(BRAWLBACK, "{}; trying again every 500 ms, logged again if that changes",
                     line);
      s_last_open_failure = std::move(line);
    }
  });

  ret = libusb_open(device, &s_handle);
  if (ret != LIBUSB_SUCCESS)
  {
    failed_step = "opening it";
    ERROR_LOG_FMT(CONTROLLERINTERFACE,
                  "libusb_open failed to open GC Adapter [Bus:{:03d}, Address:{:03d}, VID:"
                  "{:04X}, PID:{:04X}] with error {}",
                  bus, port, desc.idVendor, desc.idProduct, LibusbUtils::ErrorWrap(ret));
    return false;
  }

  bool detach_failed = false;
  ret = libusb_kernel_driver_active(s_handle, 0);
  if (ret == 1)  // 1: kernel driver is active
  {
    // On macos detaching would fail without root or entitlement.
    // We assume user is using GCAdapterDriver and therefore don't want to detach anything
#if !defined(__APPLE__)
    ret = libusb_detach_kernel_driver(s_handle, 0);
    detach_failed =
        ret < LIBUSB_SUCCESS && ret != LIBUSB_ERROR_NOT_FOUND && ret != LIBUSB_ERROR_NOT_SUPPORTED;
#endif
    if (detach_failed)
    {
      ERROR_LOG_FMT(CONTROLLERINTERFACE, "libusb_detach_kernel_driver failed: {}",
                    LibusbUtils::ErrorWrap(ret));
    }
  }
  else if (ret != 0)  // 0: kernel driver is not active, but otherwise no error.
  {
    // Neither 0 nor 1 means an error occured.
    if (ret == LIBUSB_ERROR_NOT_SUPPORTED)
    {
      // Expected outside Linux
      INFO_LOG_FMT(CONTROLLERINTERFACE, "libusb_kernel_driver_active failed: {}",
                   LibusbUtils::ErrorWrap(ret));
    }
    else
    {
      ERROR_LOG_FMT(CONTROLLERINTERFACE, "libusb_kernel_driver_active failed: {}",
                    LibusbUtils::ErrorWrap(ret));
    }
  }

  // This call makes Nyko-brand (and perhaps other) adapters work.
  // However it returns LIBUSB_ERROR_PIPE with Mayflash adapters.
  const int transfer = libusb_control_transfer(s_handle, 0x21, 11, 0x0001, 0, nullptr, 0, 1000);
  if (transfer < LIBUSB_SUCCESS)
  {
    WARN_LOG_FMT(CONTROLLERINTERFACE, "libusb_control_transfer failed: {}",
                 LibusbUtils::ErrorWrap(transfer));
  }

  // this split is needed so that we don't avoid claiming the interface when
  // detaching the kernel driver is successful
  if (detach_failed)
  {
    failed_step = "detaching its kernel driver";
    libusb_close(s_handle);
    s_handle = nullptr;
    return false;
  }

  ret = libusb_claim_interface(s_handle, 0);
  if (ret != LIBUSB_SUCCESS)
  {
    ERROR_LOG_FMT(CONTROLLERINTERFACE, "libusb_claim_interface failed: {}",
                  LibusbUtils::ErrorWrap(ret));
    failed_step = "claiming its interface";
    libusb_close(s_handle);
    s_handle = nullptr;
    return false;
  }

  NOTICE_LOG_FMT(BRAWLBACK, "{}", found);
  s_last_open_failure.clear();

  // Updating the adapter status will be done in AddGCAdapter
  status_guard.Dismiss();

  return true;
}

static void AddGCAdapter(libusb_device* device)
{
  auto [error, config] = LibusbUtils::MakeConfigDescriptor(device);
  if (error != LIBUSB_SUCCESS)
  {
    WARN_LOG_FMT(CONTROLLERINTERFACE, "libusb_get_config_descriptor failed: {}",
                 LibusbUtils::ErrorWrap(error));
  }
  for (u8 ic = 0; ic < config->bNumInterfaces; ic++)
  {
    const libusb_interface* interfaceContainer = &config->interface[ic];
    for (int i = 0; i < interfaceContainer->num_altsetting; i++)
    {
      const libusb_interface_descriptor* interface = &interfaceContainer->altsetting[i];
      for (u8 e = 0; e < interface->bNumEndpoints; e++)
      {
        const libusb_endpoint_descriptor* endpoint = &interface->endpoint[e];
        if (endpoint->bEndpointAddress & LIBUSB_ENDPOINT_IN)
          s_endpoint_in = endpoint->bEndpointAddress;
        else
          s_endpoint_out = endpoint->bEndpointAddress;
      }
    }
  }
  config.reset();

  int size = 0;
  std::array<u8, CONTROLLER_OUTPUT_INIT_PAYLOAD_SIZE> payload = {0x13};
  error = libusb_interrupt_transfer(s_handle, s_endpoint_out, payload.data(),
                                    CONTROLLER_OUTPUT_INIT_PAYLOAD_SIZE, &size, USB_TIMEOUT_MS);
  if (error != LIBUSB_SUCCESS)
  {
    WARN_LOG_FMT(CONTROLLERINTERFACE, "AddGCAdapter: libusb_interrupt_transfer failed: {}",
                 LibusbUtils::ErrorWrap(error));
  }

  s_read_adapter_thread_running.Set(true);
  s_read_adapter_thread = std::thread(ReadThreadFunc);

  s_status = AdapterStatus::Detected;
  if (s_detect_callback != nullptr)
    s_detect_callback();
  ResetRumbleLockNeeded();
}
#endif

void Shutdown()
{
  StopScanThread();
  Reset();

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  s_libusb_context.reset();
  s_status = AdapterStatus::NotDetected;
#endif

  if (s_config_callback_id)
  {
    Config::RemoveConfigChangedCallback(*s_config_callback_id);
    s_config_callback_id = std::nullopt;
  }
}

static void Reset()
{
  std::unique_lock lock(s_init_mutex, std::defer_lock);
  if (!lock.try_lock())
    return;
#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  if (s_status != AdapterStatus::Detected)
    return;
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
  if (!s_detected)
    return;
#endif

  if (s_read_adapter_thread_running.TestAndClear())
    s_read_adapter_thread.join();
  // The read thread will close the write thread

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  // The adapter keeps the last rumble it was sent after we let it go (at exit too), so a
  // controller rumbling now would go on until the adapter is unplugged.
  ResetRumbleLockNeeded();
#endif

  s_read_thread_has_init.Clear();

  s_port_states.fill({});
  for (auto& history : s_port_history)
    history.Clear();

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  s_status = AdapterStatus::NotDetected;

  if (s_handle)
  {
    const int error = libusb_release_interface(s_handle, 0);
    if (error != LIBUSB_SUCCESS)
    {
      WARN_LOG_FMT(CONTROLLERINTERFACE, "libusb_release_interface failed: {}",
                   LibusbUtils::ErrorWrap(error));
    }
    libusb_close(s_handle);
    s_handle = nullptr;
  }
  if (s_detect_callback != nullptr)
    s_detect_callback();
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
  s_detected = false;
  s_fd = 0;
#endif

  NOTICE_LOG_FMT(BRAWLBACK, "GC Adapter detached");
}

GCPadStatus Input(int chan)
{
  if (!s_is_adapter_wanted.load(std::memory_order_relaxed))
    return {};

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  if (s_handle == nullptr || s_status != AdapterStatus::Detected)
    return {};
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
  if (!s_detected || !s_fd)
    return {};
#endif

  std::lock_guard lk(s_read_mutex);

  auto& pad_state = s_port_states[chan];

  // Return the "origin" state for the first input on a new connection.
  if (pad_state.is_new_connection)
  {
    pad_state.is_new_connection = false;
    return pad_state.origin;
  }

  return pad_state.status;
}

std::optional<GCPadStatus> InputAt(int chan, Clock::time_point t)
{
  if (!s_is_adapter_wanted.load(std::memory_order_relaxed))
    return GCPadStatus{};

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  if (s_handle == nullptr || s_status != AdapterStatus::Detected)
    return GCPadStatus{};
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
  if (!s_detected || !s_fd)
    return GCPadStatus{};
#endif

  std::lock_guard lk(s_read_mutex);

  auto& pad_state = s_port_states[chan];

  // As Input: the first read on a new connection is the origin.
  if (pad_state.is_new_connection)
  {
    pad_state.is_new_connection = false;
    return pad_state.origin;
  }

  if (const GCPadStatus* pad = s_port_history[chan].At(t))
    return *pad;
  return std::nullopt;
}

GCPadStatus Peek(int chan)
{
  if (!s_is_adapter_wanted.load(std::memory_order_relaxed))
    return {};

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  if (s_handle == nullptr || s_status != AdapterStatus::Detected)
    return {};
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
  if (!s_detected || !s_fd)
    return {};
#endif

  std::lock_guard lk(s_read_mutex);
  const auto& pad_state = s_port_states[chan];
  return pad_state.is_new_connection ? GCPadStatus{} : pad_state.status;
}

// A controller's first state on a connection is its origin (the game reads every later state
// against it), as on the console. A wireless controller that drops out mid-game, or a loose cable,
// comes back while the player holds the stick, and that origin left the stick pushed the other way
// for the rest of the session (bug report #292: stick 134,24 = full up at rest; that player's logs
// had 64,111, 129,63, 29,127 too). No stick rests that far off, so a stick axis past this is held:
// it rests at the centre. True rests, a few units off, stay the controller's own.
// The triggers keep their origin as they are: players with springless triggers hold R (or L) down
// while the controller connects so that a trigger resting pressed reads as released, and a held
// trigger's origin only makes that trigger need a deeper press.
constexpr int HELD_STICK_OFF_CENTER = 32;

static bool HeldSticksToRest(GCPadStatus* pad)
{
  bool changed = false;
  const auto stick = [&changed](u8& v, u8 center) {
    if (std::abs(int{v} - int{center}) > HELD_STICK_OFF_CENTER)
    {
      v = center;
      changed = true;
    }
  };
  stick(pad->stickX, GCPadStatus::MAIN_STICK_CENTER_X);
  stick(pad->stickY, GCPadStatus::MAIN_STICK_CENTER_Y);
  stick(pad->substickX, GCPadStatus::C_STICK_CENTER_X);
  stick(pad->substickY, GCPadStatus::C_STICK_CENTER_Y);
  return changed;
}

// A controller that is still starting up reads both sticks at 0,0 (bug reports #331, #384, #424;
// held sticks are never both exactly there). Its triggers in that state are not where they rest,
// and the first state on a connection is the origin: bug report #424 (OIOL#629, launcher 0.2.18,
// "sometimes my controller reads a light r press as a full r press causing frequent random grabs.
// it stops on restart") connected so at Dolphin's start, and the game got triggers L 0 R 0 (that
// run logged no "origin reported to the game" line, which is left out only for centred sticks and
// triggers 0) for a controller whose triggers rest at 33 (its other runs: L 33 R 33), so every
// press read 33 deeper for the whole run. Such a state is not taken as a connection; the first one after it is, so the
// origin is the controller at rest, as it was in those other runs. A controller that stays so for
// STARTING_UP_WAIT is taken as it is (its sticks centred by HeldSticksToRest), as before.
constexpr auto STARTING_UP_WAIT = std::chrono::milliseconds(500);

static bool IsStartingUp(const GCPadStatus& pad)
{
  return pad.stickX == 0 && pad.stickY == 0 && pad.substickX == 0 && pad.substickY == 0;
}

// A controller back in its port this soon after it went away is the one that was there: a loose
// cable or a worn lead drops it for a payload or two (bug report #689, VON#674, launcher 0.2.48:
// "gone" then "back after 7 ms" a dozen times in a session, often as the stick was pushed). Its
// rest has not moved, so it keeps the origin it had; the state it comes back with is not one. That
// state was taken as the origin, and a held stick less than HELD_STICK_OFF_CENTER off (#689: stick
// 157,128, 30 to the right) stayed the game's centre: the stick at rest read as held left, the
// "left stick drift" of the report, until the next drop. No one unplugs a controller and plugs
// another in within this.
constexpr auto QUICK_RETURN = std::chrono::seconds(1);

// The origin of a controller back after a drop shorter than QUICK_RETURN: the one it had, with the
// buttons as they come back (PAD_GET_ORIGIN among them). Empty otherwise.
static std::optional<GCPadStatus> QuickReturnOrigin(const PortState& pad_state,
                                                    const GCPadStatus& pad, Clock::time_point now)
{
  if (pad_state.origin_reread || !pad_state.gone_at || now - *pad_state.gone_at > QUICK_RETURN)
    return std::nullopt;
  GCPadStatus origin = pad_state.origin;
  origin.button = pad.button;
  return origin;
}

// A port's controller going away and coming back mid-session, in the Brawlback log type that
// players' logs have (the "New device connected" line is CONTROLLERINTERFACE, off there). Bug
// report #421 (BIRD#263, a box and PhobGCCs on the adapter): the controllers kept rebooting (a box
// back in its default mode, its "P+ mode" gone), one of them 127 ms after the player's own KO,
// which Brawl rumbles; a Phob that rebooted at its motor starts was bug report #331. Whether the
// motor was on when the port went empty says whether the game's rumble takes the controller down.
// The CPU thread's motor commands (Output) as the read thread sees them.
static std::array<std::atomic<bool>, SerialInterface::MAX_SI_CHANNELS> s_motor_on{};
static std::array<std::atomic<Clock::rep>, SerialInterface::MAX_SI_CHANNELS> s_motor_changed_at{};
// Read thread only.
static std::array<std::optional<Clock::time_point>, SerialInterface::MAX_SI_CHANNELS>
    s_port_gone_at;
static std::array<int, SerialInterface::MAX_SI_CHANNELS> s_port_events_logged{};
// A loose cable can flap many times a second; the first ones say what happens.
constexpr int PORT_EVENTS_LOGGED_MAX = 40;

static void NoteMotor(int chan, bool on)
{
  s_motor_changed_at[chan].store(Clock::now().time_since_epoch().count(),
                                 std::memory_order_relaxed);
  s_motor_on[chan].store(on, std::memory_order_relaxed);
}

static std::string MotorText(int chan, Clock::time_point now)
{
  const Clock::rep changed = s_motor_changed_at[chan].load(std::memory_order_relaxed);
  if (changed == 0)
    return "motor never switched";
  const auto ms = std::chrono::duration_cast<std::chrono::milliseconds>(
                      now - Clock::time_point(Clock::duration(changed)))
                      .count();
  return fmt::format("motor {} for {} ms",
                     s_motor_on[chan].load(std::memory_order_relaxed) ? "on" : "off", ms);
}

static std::string OriginText(const GCPadStatus& origin)
{
  return fmt::format("origin: stick {},{} C-stick {},{} L {} R {}", origin.stickX, origin.stickY,
                     origin.substickX, origin.substickY, origin.triggerLeft, origin.triggerRight);
}

// The origin is where a reconnection's triggers read from now on: a trigger held as the
// controller comes back (as when it reboots mid-match while shielding) needs that much more press.
static void LogPortEvent(int chan, bool connected, u8 status, Clock::time_point now,
                         const GCPadStatus& origin = {}, const GCPadStatus* read = nullptr)
{
  if (s_port_events_logged[chan] >= PORT_EVENTS_LOGGED_MAX)
    return;
  ++s_port_events_logged[chan];
  const char* const more = s_port_events_logged[chan] == PORT_EVENTS_LOGGED_MAX ?
                               " (no more of these for this port)" :
                               "";
  if (!connected)
  {
    s_port_gone_at[chan] = now;
    NOTICE_LOG_FMT(BRAWLBACK, "GC adapter: port {} controller gone ({}){}", chan + 1,
                   MotorText(chan, now), more);
    return;
  }
  // The status byte: 0x10 wired, 0x20 wireless; 0x04 is read as the adapter's second (power)
  // cable plugged in, the one the motors run on.
  if (s_port_gone_at[chan])
  {
    const auto ms =
        std::chrono::duration_cast<std::chrono::milliseconds>(now - *s_port_gone_at[chan]).count();
    // read: the state it came back with, when it kept its origin (QuickReturnOrigin).
    const std::string kept =
        read ? fmt::format(" kept from before; read: stick {},{} C-stick {},{} L {} R {}",
                           read->stickX, read->stickY, read->substickX, read->substickY,
                           read->triggerLeft, read->triggerRight) :
               "";
    NOTICE_LOG_FMT(BRAWLBACK,
                   "GC adapter: port {} controller back after {} ms (status {:02x}, {}; {}{}){}",
                   chan + 1, ms, status, MotorText(chan, now), OriginText(origin), kept, more);
  }
  else
  {
    NOTICE_LOG_FMT(BRAWLBACK,
                   "GC adapter: port {} controller connected (status {:02x}, {}; {}){}", chan + 1,
                   status, MotorText(chan, now), OriginText(origin), more);
  }
}

// Get ControllerType from first byte in input payload.
static ControllerType IdentifyControllerType(u8 data)
{
  if (Common::ExtractBit<4>(data))
    return ControllerType::Wired;

  if (Common::ExtractBit<5>(data))
    return ControllerType::Wireless;

  return ControllerType::None;
}

void ProcessInputPayload(const u8* data, std::size_t size)
{
  ProcessInputPayloadAt(data, size, Clock::now());
}

void ProcessPayloadForTest(const u8* data, std::size_t size, Clock::time_point now)
{
  ProcessInputPayloadAt(data, size, now);
}

static void ProcessInputPayloadAt(const u8* data, std::size_t size, Clock::time_point now)
{
  if (size != CONTROLLER_INPUT_PAYLOAD_EXPECTED_SIZE
#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
      || data[0] != LIBUSB_DT_HID
#endif
  )
  {
    // This can occur for a few frames on initialization.
    ERROR_LOG_FMT(CONTROLLERINTERFACE, "error reading payload (size: {}, type: {:02x})", size,
                  data[0]);
  }
  else
  {
    const ReportHook hook = s_report_hook.load(std::memory_order_acquire);
    std::array<std::optional<GCPadStatus>, SerialInterface::MAX_SI_CHANNELS> reports;
    std::unique_lock lk(s_read_mutex);

    for (int chan = 0; chan != SerialInterface::MAX_SI_CHANNELS; ++chan)
    {
      const u8* const channel_data = &data[1 + (9 * chan)];

      auto type = IdentifyControllerType(channel_data[0]);

      auto& pad_state = s_port_states[chan];

      GCPadStatus pad = {};

      if (type != ControllerType::None)
      {
        const u8 b1 = channel_data[1];
        const u8 b2 = channel_data[2];

        if (Common::ExtractBit<0>(b1))
          pad.button |= PAD_BUTTON_A;
        if (Common::ExtractBit<1>(b1))
          pad.button |= PAD_BUTTON_B;
        if (Common::ExtractBit<2>(b1))
          pad.button |= PAD_BUTTON_X;
        if (Common::ExtractBit<3>(b1))
          pad.button |= PAD_BUTTON_Y;

        if (Common::ExtractBit<4>(b1))
          pad.button |= PAD_BUTTON_LEFT;
        if (Common::ExtractBit<5>(b1))
          pad.button |= PAD_BUTTON_RIGHT;
        if (Common::ExtractBit<6>(b1))
          pad.button |= PAD_BUTTON_DOWN;
        if (Common::ExtractBit<7>(b1))
          pad.button |= PAD_BUTTON_UP;

        if (Common::ExtractBit<0>(b2))
          pad.button |= PAD_BUTTON_START;
        if (Common::ExtractBit<1>(b2))
          pad.button |= PAD_TRIGGER_Z;
        if (Common::ExtractBit<2>(b2))
          pad.button |= PAD_TRIGGER_R;
        if (Common::ExtractBit<3>(b2))
          pad.button |= PAD_TRIGGER_L;

        pad.stickX = channel_data[3];
        pad.stickY = channel_data[4];
        pad.substickX = channel_data[5];
        pad.substickY = channel_data[6];
        pad.triggerLeft = channel_data[7];
        pad.triggerRight = channel_data[8];
      }

      // A controller still starting up is not connected yet (IsStartingUp).
      std::optional<Clock::duration> started_up_after;
      if (type == ControllerType::None)
      {
        pad_state.starting_since.reset();
      }
      else if (pad_state.controller_type == ControllerType::None)
      {
        if (IsStartingUp(pad))
        {
          if (!pad_state.starting_since)
            pad_state.starting_since = now;
          if (now - *pad_state.starting_since < STARTING_UP_WAIT)
          {
            type = ControllerType::None;
            pad = {};
          }
        }
        if (type != ControllerType::None && pad_state.starting_since)
        {
          started_up_after = now - *pad_state.starting_since;
          pad_state.starting_since.reset();
        }
      }

      if (type == ControllerType::None && !Core::WantsDeterminism())
      {
        // This is a hack to prevent a desync due to SI devices
        // being different and returning different values.
        // The corresponding code in DeviceGCAdapter has the same check
        pad.button = PAD_ERR_STATUS;
      }

      if (type != ControllerType::None && pad_state.controller_type == ControllerType::None)
      {
        NOTICE_LOG_FMT(CONTROLLERINTERFACE, "New device connected to Port {} of Type: {:02x}",
                       chan + 1, channel_data[0]);

        pad.button |= PAD_GET_ORIGIN;
        if (started_up_after)
        {
          NOTICE_LOG_FMT(
              BRAWLBACK,
              "GC adapter: port {} controller read as starting up (both sticks 0,0) for {} ms; "
              "origin: stick {},{} C-stick {},{} L {} R {}",
              chan + 1,
              std::chrono::duration_cast<std::chrono::milliseconds>(*started_up_after).count(),
              pad.stickX, pad.stickY, pad.substickX, pad.substickY, pad.triggerLeft,
              pad.triggerRight);
        }
        const GCPadStatus read = pad;
        const std::optional<GCPadStatus> kept = QuickReturnOrigin(pad_state, pad, now);
        if (kept)
          pad = *kept;
        else if (HeldSticksToRest(&pad))
        {
          NOTICE_LOG_FMT(BRAWLBACK,
                         "GC adapter: port {} controller connected while held (stick {},{} C-stick "
                         "{},{} L {} R {}); at rest: stick {},{} C-stick {},{}",
                         chan + 1, channel_data[3], channel_data[4], channel_data[5],
                         channel_data[6], channel_data[7], channel_data[8], pad.stickX, pad.stickY,
                         pad.substickX, pad.substickY);
        }
        // Bug report #623 (SALT#741, launcher 0.2.44) had a "back after 23886 ms" line with no
        // "gone" before it, 24 s after a real 454 ms drop: this, or the adapter reopened (Setup),
        // which logged nothing then. Every run's second "connected" line at boot is this.
        if (pad_state.origin_reread)
        {
          pad_state.origin_reread = false;
          NOTICE_LOG_FMT(BRAWLBACK,
                         "GC adapter: port {} controller's origin read again (the emulated "
                         "controller was made anew); {}",
                         chan + 1, OriginText(pad));
        }
        else
        {
          LogPortEvent(chan, true, channel_data[0], now, pad, kept ? &read : nullptr);
        }
        pad_state.gone_at.reset();
        pad_state.origin = pad;
        pad_state.is_new_connection = true;
        s_port_history[chan].Clear();  // not the controller that was there before
      }

      if (type == ControllerType::None && pad_state.controller_type != ControllerType::None)
      {
        pad_state.gone_at = now;
        LogPortEvent(chan, false, channel_data[0], now);
      }

      pad_state.controller_type = type;
      pad_state.status = pad;
      s_port_history[chan].Push(now, pad);
      if (hook && type != ControllerType::None && !pad_state.is_new_connection)
        reports[chan] = pad;
    }
    lk.unlock();

    for (int chan = 0; chan != SerialInterface::MAX_SI_CHANNELS; ++chan)
    {
      if (reports[chan])
        hook(chan, *reports[chan], now);
    }
  }
}

void SetReportHook(ReportHook hook)
{
  s_report_hook.store(hook, std::memory_order_release);
}

bool DeviceConnected(int chan)
{
  std::lock_guard lk(s_read_mutex);
  return s_port_states[chan].controller_type != ControllerType::None;
}

std::optional<GCPadStatus> Origin(int chan)
{
  std::lock_guard lk(s_read_mutex);
  const auto& pad_state = s_port_states[chan];
  if (pad_state.controller_type == ControllerType::None)
    return std::nullopt;
  return pad_state.origin;
}

void ResetDeviceType(int chan)
{
  std::lock_guard lk(s_read_mutex);
  auto& pad_state = s_port_states[chan];
  pad_state.origin_reread = pad_state.controller_type != ControllerType::None;
  pad_state.controller_type = ControllerType::None;
}

void ResetRumble()
{
#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  std::unique_lock lock(s_init_mutex, std::defer_lock);
  if (!lock.try_lock())
    return;
  ResetRumbleLockNeeded();
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
  std::array<u8, CONTROLLER_OUTPUT_RUMBLE_PAYLOAD_SIZE> rumble = {0x11, 0, 0, 0, 0};
  {
    std::lock_guard lk(s_write_mutex);
    s_controller_write_payload = rumble;
    s_controller_write_payload_size.store(CONTROLLER_OUTPUT_RUMBLE_PAYLOAD_SIZE);
  }
  s_write_happened.Set();
#endif
}

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
// Needs to be called when s_init_mutex is locked in order to avoid
// being called while the libusb state is being reset
static void ResetRumbleLockNeeded()
{
  if (s_handle == nullptr || s_status != AdapterStatus::Detected ||
      !s_is_adapter_wanted.load(std::memory_order_relaxed))
  {
    return;
  }

  s_controller_rumble.fill(0);
  for (int chan = 0; chan != SerialInterface::MAX_SI_CHANNELS; ++chan)
  {
    if (s_motor_on[chan].load(std::memory_order_relaxed))
      NoteMotor(chan, false);
  }

  std::array<u8, CONTROLLER_OUTPUT_RUMBLE_PAYLOAD_SIZE> rumble = {
      0x11, s_controller_rumble[0], s_controller_rumble[1], s_controller_rumble[2],
      s_controller_rumble[3]};

  int size = 0;
  const int error =
      libusb_interrupt_transfer(s_handle, s_endpoint_out, rumble.data(),
                                CONTROLLER_OUTPUT_RUMBLE_PAYLOAD_SIZE, &size, USB_TIMEOUT_MS);
  if (error != LIBUSB_SUCCESS)
  {
    WARN_LOG_FMT(CONTROLLERINTERFACE, "ResetRumbleLockNeeded: libusb_interrupt_transfer failed: {}",
                 LibusbUtils::ErrorWrap(error));
  }

  INFO_LOG_FMT(CONTROLLERINTERFACE, "Rumble state reset");
}
#endif

void Output(int chan, u8 rumble_command)
{
  if (!s_is_adapter_wanted.load(std::memory_order_relaxed) ||
      !s_config_rumble_enabled[chan].load(std::memory_order_relaxed))
    return;

#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  if (s_handle == nullptr)
    return;
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
  if (!s_detected || !s_fd)
    return;
#endif

  // Skip over rumble commands if it has not changed or the controller is wireless
  if (rumble_command != s_controller_rumble[chan] &&
      s_port_states[chan].controller_type != ControllerType::Wireless)
  {
    s_controller_rumble[chan] = rumble_command;
    NoteMotor(chan, rumble_command != 0);
    std::array<u8, CONTROLLER_OUTPUT_RUMBLE_PAYLOAD_SIZE> rumble = {
        0x11, s_controller_rumble[0], s_controller_rumble[1], s_controller_rumble[2],
        s_controller_rumble[3]};
    {
#if GCADAPTER_USE_ANDROID_IMPLEMENTATION
      std::lock_guard lk(s_write_mutex);
#endif
      s_controller_write_payload = rumble;
      s_controller_write_payload_size.store(CONTROLLER_OUTPUT_RUMBLE_PAYLOAD_SIZE);
    }
    s_write_happened.Set();
  }
}

bool IsDetected(const char** error_message)
{
#if GCADAPTER_USE_LIBUSB_IMPLEMENTATION
  if (s_status != AdapterStatus::Error)
  {
    if (error_message)
      *error_message = nullptr;

    return s_status == AdapterStatus::Detected;
  }

  if (error_message)
    *error_message = libusb_strerror(s_adapter_error.load());

  return false;
#elif GCADAPTER_USE_ANDROID_IMPLEMENTATION
  return s_detected;
#endif
}

double GetCurrentPollRate()
{
  return s_adapter_poll_rate.load(std::memory_order_relaxed);
}

bool IsReadingAtReducedRate()
{
  return s_consecutive_slow_transfers > 80;
}


}  // namespace GCAdapter
