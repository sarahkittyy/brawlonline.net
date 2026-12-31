// Copyright 2026 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "BrawlOnline/Online/TagCheck.h"

#include <algorithm>
#include <chrono>
#include <condition_variable>
#include <deque>
#include <map>
#include <mutex>
#include <optional>
#include <string>
#include <thread>
#include <utility>

#include <picojson.h>

#include "BrawlOnline/Config/OnlineSettings.h"
#include "BrawlOnline/Online/OnlineClient.h"
#include "BrawlOnline/Online/User.h"
#include "BrawlOnline/Rollback/PeerData.h"
#include "Common/HttpRequest.h"
#include "Common/Logging/Log.h"
#include "Common/StringUtil.h"
#include "Common/Thread.h"

namespace Online::TagCheck
{
namespace
{
using Clock = std::chrono::steady_clock;

constexpr auto HTTP_TIMEOUT = std::chrono::seconds(4);
constexpr auto ASK_AGAIN = std::chrono::seconds(60);
// How long a lock-in waits for the answer (0.2-1.7 s in bug report #1173's log). HTTP_TIMEOUT is the
// connect's and a stalled transfer's, not the whole request's.
constexpr auto MAX_WAIT = std::chrono::seconds(5);

enum class Verdict
{
  Asking,
  Shown,
  Hidden,
  Failed,  // shown, asked again after ASK_AGAIN
};

struct Entry
{
  Verdict verdict = Verdict::Asking;
  Clock::time_point at{};  // asked, then answered
};

std::mutex s_mutex;  // guards everything below
std::condition_variable s_cv;
std::map<std::u16string, Entry> s_tags;
std::deque<std::u16string> s_queue;
std::thread s_worker;
bool s_stop = false;

Verdict Ask(const std::u16string& tag)
{
  const UserInfo info = Client::GetUser().GetUserInfo();
  std::string url = Config::GetAccountsUrl();
  while (!url.empty() && url.back() == '/')
    url.pop_back();
  if (info.uid.empty() || info.play_key.empty() || url.empty())
    return Verdict::Failed;

  picojson::object body;
  body["uid"] = picojson::value(info.uid);
  body["playKey"] = picojson::value(info.play_key);
  body["tag"] = picojson::value(UTF16ToUTF8(tag));
  Common::HttpRequest request(HTTP_TIMEOUT);
  const auto response = request.Post(url + "/v1/tag-check", picojson::value(body).serialize(),
                                     {{"Content-Type", "application/json"}},
                                     Common::HttpRequest::AllowedReturnCodes::All);
  const s32 code = response ? request.GetLastResponseCode() : 0;
  if (code == 200)
  {
    const std::string text(response->begin(), response->end());
    picojson::value v;
    if (Gprb::PeerData::JsonSafeToParse(text, 16) && picojson::parse(v, text).empty() &&
        v.is<picojson::object>())
    {
      const auto& o = v.get<picojson::object>();
      const auto it = o.find("allowed");
      if (it != o.end() && it->second.is<bool>())
        return it->second.get<bool>() ? Verdict::Shown : Verdict::Hidden;
    }
  }
  WARN_LOG_FMT(NETPLAY, "Online: the name tag was not checked (HTTP {}); it is shown", code);
  return Verdict::Failed;
}

void WorkerLoop()
{
  Common::SetCurrentThreadName("Online tag check");
  std::unique_lock lk(s_mutex);
  while (true)
  {
    s_cv.wait(lk, [] { return s_stop || !s_queue.empty(); });
    if (s_stop)
      return;
    const std::u16string tag = std::move(s_queue.front());
    s_queue.pop_front();
    lk.unlock();
    const Verdict verdict = Ask(tag);
    if (verdict == Verdict::Hidden)
      NOTICE_LOG_FMT(NETPLAY, "Online: the name tag '{}' is not shown to other players", UTF16ToUTF8(tag));
    lk.lock();
    s_tags[tag] = {verdict, Clock::now()};
  }
}

// Under s_mutex.
void Enqueue(const std::u16string& tag)
{
  s_queue.push_back(tag);
  if (!s_worker.joinable())
  {
    s_stop = false;
    s_worker = std::thread(WorkerLoop);
  }
  s_cv.notify_all();
}
}  // namespace

Answer Check(const std::u16string& tag)
{
  if (tag.empty())
    return Answer::Show;
  {
    std::lock_guard lk(s_mutex);
    if (const auto it = s_tags.find(tag); it != s_tags.end())
    {
      Entry& e = it->second;
      if (e.verdict == Verdict::Failed && Clock::now() - e.at >= ASK_AGAIN &&
          std::find(s_queue.begin(), s_queue.end(), tag) == s_queue.end())
      {
        e.at = Clock::now();
        Enqueue(tag);
      }
      if (e.verdict == Verdict::Asking)
        return Clock::now() - e.at < MAX_WAIT ? Answer::Wait : Answer::Hide;
      return e.verdict == Verdict::Hidden ? Answer::Hide : Answer::Show;
    }
  }
  if (!Client::GetUser().IsLoggedIn())
    return Answer::Show;
  std::lock_guard lk(s_mutex);
  if (s_tags.try_emplace(tag, Entry{Verdict::Asking, Clock::now()}).second)
    Enqueue(tag);
  return Answer::Wait;
}

void Shutdown()
{
  std::thread worker;
  {
    std::lock_guard lk(s_mutex);
    s_stop = true;
    s_queue.clear();
    s_tags.clear();
    worker = std::move(s_worker);
    s_cv.notify_all();
  }
  if (worker.joinable())
    worker.join();
}
}  // namespace Online::TagCheck
