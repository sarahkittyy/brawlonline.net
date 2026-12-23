// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "VideoCommon/LiveView.h"

#include <algorithm>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstring>
#include <memory>
#include <mutex>
#include <string>
#include <thread>
#include <utility>
#include <vector>

#include <fmt/format.h>
#include <tinygltf/stb_image_write.h>

#include "Common/Logging/Log.h"
#include "Common/SocketContext.h"
#include "Common/Thread.h"

#ifdef _WIN32
#include <winsock2.h>
#include <ws2tcpip.h>
using Socket = SOCKET;
constexpr Socket NO_SOCKET = INVALID_SOCKET;
static void CloseSocket(Socket s)
{
  closesocket(s);
}
#else
#include <arpa/inet.h>
#include <netinet/in.h>
#include <sys/select.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <unistd.h>
using Socket = int;
constexpr Socket NO_SOCKET = -1;
static void CloseSocket(Socket s)
{
  close(s);
}
#endif

namespace LiveView
{
namespace
{
// The page's <img> and maybe a second look (a reload); more are refused.
constexpr size_t MAX_WATCHERS = 4;
constexpr int JPEG_QUALITY = 80;
std::atomic<int> s_quality{JPEG_QUALITY};
std::atomic<int> s_key{-1};
constexpr char BOUNDARY[] = "liveviewframe";

std::mutex s_mutex;  // the fields below but the frame
std::thread s_server;
std::thread s_encoder;
std::atomic<bool> s_run{false};
std::atomic<int> s_port{0};
std::atomic<int> s_width{640};
std::atomic<int> s_height{360};
std::atomic<int> s_interval_us{1'000'000 / 30};
std::atomic<bool> s_held{false};
std::vector<Socket> s_watchers;
std::atomic<size_t> s_watching{0};
std::unique_ptr<Common::SocketContext> s_sockets;

// The next frame to encode (`s_frame_ready`), filled by AddFrame; the encoder takes it and encodes
// its own copy, so the game's next frame can come in meanwhile. (With one buffer, filled only while
// the encoder was idle, the next frame came about 2 ms after the last one went in, at the end of
// the game's frame, and was refused: every other frame, 30 a second.) A frame not yet taken when
// another comes is replaced by it.
std::mutex s_frame_mutex;
std::condition_variable s_frame_cv;
std::vector<u8> s_frame;
int s_frame_width = 0;
int s_frame_height = 0;
bool s_frame_ready = false;
// The encoder's figures since s_stat_since (its thread only), and frames replaced before taken.
std::chrono::steady_clock::time_point s_stat_since = std::chrono::steady_clock::now();
int s_stat_frames = 0;
std::chrono::steady_clock::duration s_stat_encode{};
int s_stat_replaced = 0;  // (under s_frame_mutex)
int s_stat_dropped = 0;
std::chrono::steady_clock::time_point s_last_frame;

bool SendAll(Socket s, const char* data, size_t size)
{
  while (size > 0)
  {
#ifdef MSG_NOSIGNAL
    const auto sent = send(s, data, static_cast<int>(std::min<size_t>(size, 1 << 20)), MSG_NOSIGNAL);
#else
    const auto sent = send(s, data, static_cast<int>(std::min<size_t>(size, 1 << 20)), 0);
#endif
    if (sent <= 0)
      return false;
    data += sent;
    size -= static_cast<size_t>(sent);
  }
  return true;
}

void SetTimeouts(Socket s)
{
#ifdef _WIN32
  const DWORD ms = 1000;
  setsockopt(s, SOL_SOCKET, SO_SNDTIMEO, reinterpret_cast<const char*>(&ms), sizeof(ms));
  setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, reinterpret_cast<const char*>(&ms), sizeof(ms));
#else
  timeval tv{1, 0};
  setsockopt(s, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof(tv));
  setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
#ifdef SO_NOSIGPIPE
  const int one = 1;
  setsockopt(s, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof(one));
#endif
#endif
}

// A watcher's request (any path: there is one view) read up to its blank line, then the stream's
// header. False when it went away first.
bool Greet(Socket s)
{
  std::string request;
  char buf[1024];
  while (request.find("\r\n\r\n") == std::string::npos && request.size() < 8192)
  {
    const auto got = recv(s, buf, sizeof(buf), 0);
    if (got <= 0)
      return false;
    request.append(buf, static_cast<size_t>(got));
  }
  const std::string header = fmt::format(
      "HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary={}\r\n"
      "Cache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
      BOUNDARY);
  return SendAll(s, header.data(), header.size());
}

void Serve(Socket listener)
{
  Common::SetCurrentThreadName("Live view server");
  while (s_run)
  {
    fd_set read_set;
    FD_ZERO(&read_set);
    FD_SET(listener, &read_set);
    timeval tv{0, 200'000};
    if (select(static_cast<int>(listener) + 1, &read_set, nullptr, nullptr, &tv) <= 0)
      continue;
    const Socket s = accept(listener, nullptr, nullptr);
    if (s == NO_SOCKET)
      continue;
    SetTimeouts(s);
    if (s_watching >= MAX_WATCHERS || !Greet(s))
    {
      CloseSocket(s);
      continue;
    }
    std::lock_guard lk(s_mutex);
    s_watchers.push_back(s);
    s_watching = s_watchers.size();
    INFO_LOG_FMT(VIDEO, "Live view: a watcher came ({} now)", s_watchers.size());
  }
  CloseSocket(listener);
  std::lock_guard lk(s_mutex);
  for (const Socket s : s_watchers)
    CloseSocket(s);
  s_watchers.clear();
  s_watching = 0;
}

void WriteJpeg(void* context, void* data, int size)
{
  auto* out = static_cast<std::vector<u8>*>(context);
  const auto* bytes = static_cast<const u8*>(data);
  out->insert(out->end(), bytes, bytes + size);
}

void Encode()
{
  Common::SetCurrentThreadName("Live view encoder");
  std::vector<u8> jpeg;
  std::vector<u8> frame;
  int width = 0, height = 0, replaced = 0;
  while (true)
  {
    {
      std::unique_lock lk(s_frame_mutex);
      s_frame_cv.wait(lk, [] { return !s_run || s_frame_ready; });
      if (!s_run)
        return;
      std::swap(frame, s_frame);
      width = s_frame_width;
      height = s_frame_height;
      s_frame_ready = false;
      replaced = std::exchange(s_stat_replaced, 0);
    }
    jpeg.clear();
    const auto t0 = std::chrono::steady_clock::now();
    stbi_write_jpg_to_func(&WriteJpeg, &jpeg, width, height, 4, frame.data(), s_quality.load());
    s_stat_encode += std::chrono::steady_clock::now() - t0;
    const std::string head = fmt::format("--{}\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                                         BOUNDARY, jpeg.size());
    {
      std::lock_guard lk(s_mutex);
      for (auto it = s_watchers.begin(); it != s_watchers.end();)
      {
        if (SendAll(*it, head.data(), head.size()) &&
            SendAll(*it, reinterpret_cast<const char*>(jpeg.data()), jpeg.size()) &&
            SendAll(*it, "\r\n", 2))
        {
          ++it;
          continue;
        }
        CloseSocket(*it);
        it = s_watchers.erase(it);
        INFO_LOG_FMT(VIDEO, "Live view: a watcher went ({} left)", s_watchers.size());
      }
      s_watching = s_watchers.size();
    }
    // Every 10 s, how many frames went out and what each cost (the game's 60 a second is the aim).
    ++s_stat_frames;
    s_stat_dropped += replaced;
    const auto now = std::chrono::steady_clock::now();
    if (now - s_stat_since >= std::chrono::seconds(10))
    {
      const double secs = std::chrono::duration<double>(now - s_stat_since).count();
      INFO_LOG_FMT(VIDEO, "Live view: {:.1f} frames a second ({} left out), {} KB and {:.1f} ms to encode each",
                   s_stat_frames / secs, s_stat_dropped, jpeg.size() / 1024,
                   std::chrono::duration<double, std::milli>(s_stat_encode).count() /
                       std::max(1, s_stat_frames));
      s_stat_since = now;
      s_stat_frames = 0;
      s_stat_dropped = 0;
      s_stat_encode = {};
    }
  }
}
}  // namespace

int Start(int width, int height, int fps)
{
  s_width = std::clamp(width, 64, 1920) & ~1;
  s_height = std::clamp(height, 64, 1080) & ~1;
  s_interval_us = 1'000'000 / std::clamp(fps, 1, 60);
  s_held = false;
  if (s_run)
    return s_port;
  s_sockets = std::make_unique<Common::SocketContext>();
  const Socket listener = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
  if (listener == NO_SOCKET)
    return 0;
  sockaddr_in addr{};
  addr.sin_family = AF_INET;
  addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
  addr.sin_port = 0;
  socklen_t len = sizeof(addr);
  if (bind(listener, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) != 0 ||
      listen(listener, 4) != 0 ||
      getsockname(listener, reinterpret_cast<sockaddr*>(&addr), &len) != 0)
  {
    ERROR_LOG_FMT(VIDEO, "Live view: could not listen on 127.0.0.1");
    CloseSocket(listener);
    return 0;
  }
  s_port = ntohs(addr.sin_port);
  s_run = true;
  s_server = std::thread(Serve, listener);
  s_encoder = std::thread(Encode);
  INFO_LOG_FMT(VIDEO, "Live view on 127.0.0.1:{} ({}x{} at most, {} a second)", s_port.load(),
               s_width.load(), s_height.load(), 1'000'000 / s_interval_us);
  return s_port;
}

void SetQuality(int quality)
{
  s_quality = std::clamp(quality, 1, 100);
}

void SetKeyColour(int rgb)
{
  s_key = rgb < 0 ? -1 : (rgb & 0xFFFFFF);
}

int KeyColour()
{
  return s_key.load();
}

void Stop()
{
  if (!s_run.exchange(false))
    return;
  {
    std::lock_guard lk(s_frame_mutex);
    s_frame_cv.notify_all();
  }
  if (s_server.joinable())
    s_server.join();
  if (s_encoder.joinable())
    s_encoder.join();
  s_port = 0;
  {
    std::lock_guard lk(s_frame_mutex);
    s_frame_ready = false;
  }
  s_sockets.reset();
  INFO_LOG_FMT(VIDEO, "Live view stopped");
}

int Port()
{
  return s_port;
}

void SetHeld(bool held)
{
  s_held = held;
}

bool Watched()
{
  return s_run && s_watching != 0;
}

bool WantsFrames()
{
  if (!s_run || s_watching == 0 || s_held)
    return false;
  // At 60 a second every frame the game shows. (The time is the last frame's arrival from the
  // readback, a few ms after its present: an interval of 16.7 ms, even three quarters of it, let
  // only every other one in.)
  const int interval_us = s_interval_us.load();
  return interval_us <= 1'000'000 / 60 ||
         std::chrono::steady_clock::now() - s_last_frame >= std::chrono::microseconds(interval_us * 3 / 4);
}

void FitSize(int src_width, int src_height, int* width, int* height)
{
  const int max_w = s_width, max_h = s_height;
  if (src_width <= 0 || src_height <= 0)
  {
    *width = max_w;
    *height = max_h;
    return;
  }
  // The picture's aspect within the view's size.
  if (static_cast<s64>(src_width) * max_h > static_cast<s64>(src_height) * max_w)
  {
    *width = max_w;
    *height = static_cast<int>(static_cast<s64>(max_w) * src_height / src_width);
  }
  else
  {
    *height = max_h;
    *width = static_cast<int>(static_cast<s64>(max_h) * src_width / src_height);
  }
  *width = std::max(2, *width & ~1);
  *height = std::max(2, *height & ~1);
}

void AddFrame(const u8* rgba, int width, int height, int stride)
{
  if (!s_run || s_watching == 0 || width <= 0 || height <= 0)
    return;
  {
    std::lock_guard lk(s_frame_mutex);
    if (s_frame_ready)
      ++s_stat_replaced;
    s_frame.resize(static_cast<size_t>(width) * height * 4);
    for (int y = 0; y < height; ++y)
      std::memcpy(s_frame.data() + static_cast<size_t>(y) * width * 4, rgba + static_cast<size_t>(y) * stride,
                  static_cast<size_t>(width) * 4);
    s_frame_width = width;
    s_frame_height = height;
    s_last_frame = std::chrono::steady_clock::now();
    s_frame_ready = true;
  }
  s_frame_cv.notify_one();
}
}  // namespace LiveView
