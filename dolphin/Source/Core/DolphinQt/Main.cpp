// Copyright 2015 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#ifdef _WIN32
#include <cstdio>
#include <string>
#include <vector>

#include <windows.h>
#endif

#ifdef __linux__
#include <csignal>
#include <cstdlib>
#include <cstring>
#if __has_include(<execinfo.h>)
#include <execinfo.h>
#include <sys/prctl.h>
#include <unistd.h>
#define DOLPHIN_LINUX_CRASH_STACK 1
#endif
#endif

#include <OptionParser.h>
#include <QAbstractEventDispatcher>
#include <QApplication>
#include <QObject>
#include <QPushButton>
#include <QWidget>

#include "Common/CommonFuncs.h"
#include "Common/Config/Config.h"
#include "Common/MsgHandler.h"
#include "Common/ScopeGuard.h"
#include "Common/StringUtil.h"

#include "Core/Boot/Boot.h"
#include "Core/Config/MainSettings.h"
#include "Core/Core.h"
#include "Core/DolphinAnalytics.h"
#include "Core/Harness/Harness.h"
#include "Core/Online/ModsRoom.h"
#include "Core/Rollback/MachineSession.h"
#include "Core/Rollback/ReplayPlayback.h"
#include "Core/System.h"

#include "DolphinQt/CrashReporter.h"
#include "DolphinQt/HangWatchdog.h"
#include "DolphinQt/Host.h"
#include "DolphinQt/MainWindow.h"
#include "DolphinQt/QtUtils/AnalyticsPrompt.h"
#include "DolphinQt/QtUtils/ModalMessageBox.h"
#include "DolphinQt/QtUtils/RunOnObject.h"
#ifdef _WIN32
#include "DolphinQt/QtUtils/SetWindowDecorations.h"
#endif
#include "DolphinQt/Resources.h"
#include "DolphinQt/Settings.h"
#include "DolphinQt/Settings/PathPane.h"
#include "DolphinQt/Translation.h"

#include "UICommon/CommandLineParse.h"
#include "UICommon/UICommon.h"

static bool QtMsgAlertHandler(const char* caption, const char* text, bool yes_no,
                              Common::MsgType style)
{
  const bool called_from_cpu_thread = Core::IsCPUThread();
  const bool called_from_gpu_thread = Core::IsGPUThread();

  std::optional<bool> r = RunOnObject(QApplication::instance(), [&] {
    // If we were called from the CPU/GPU thread, set us as the CPU/GPU thread.
    // This information is used in order to avoid deadlocks when calling e.g.
    // Core::CPUThreadGuard.

    Common::ScopeGuard cpu_scope_guard(&Core::UndeclareAsCPUThread);
    Common::ScopeGuard gpu_scope_guard(&Core::UndeclareAsGPUThread);

    if (!called_from_cpu_thread)
      cpu_scope_guard.Dismiss();
    if (!called_from_gpu_thread)
      gpu_scope_guard.Dismiss();

    if (called_from_cpu_thread)
      Core::DeclareAsCPUThread();
    if (called_from_gpu_thread)
      Core::DeclareAsGPUThread();

    ModalMessageBox message_box(QApplication::activeWindow(), Qt::ApplicationModal);
    message_box.setWindowTitle(QString::fromUtf8(caption));
    message_box.setText(QString::fromUtf8(text));

    message_box.setStandardButtons(yes_no ? QMessageBox::Yes | QMessageBox::No : QMessageBox::Ok);
    if (style == Common::MsgType::Warning)
      message_box.addButton(QMessageBox::Ignore)->setText(QObject::tr("Ignore for this session"));

    message_box.setIcon([&] {
      switch (style)
      {
      case Common::MsgType::Information:
        return QMessageBox::Information;
      case Common::MsgType::Question:
        return QMessageBox::Question;
      case Common::MsgType::Warning:
        return QMessageBox::Warning;
      case Common::MsgType::Critical:
        return QMessageBox::Critical;
      }
      // appease MSVC
      return QMessageBox::NoIcon;
    }());

    const int button = message_box.exec();
    if (button == QMessageBox::Yes)
      return true;

    if (button == QMessageBox::Ignore)
    {
      Config::SetCurrent(Config::MAIN_USE_PANIC_HANDLERS, false);
      return true;
    }

    return false;
  });
  if (r.has_value())
    return *r;
  return false;
}

#ifdef DOLPHIN_LINUX_CRASH_STACK
// A crash on Linux (abort, glibc's "double free or corruption" among them, a segfault Dolphin's
// fastmem handler passes on, ...) writes the crashing thread's stack to stderr, which the launcher
// copies into its main.log, the log a bug report sends; then the signal does what it would have
// (a core dump, the exit status). Before this a crash left one line from glibc and nothing that
// says which library or call it was in (bug report #287: the render Dolphin on an NVIDIA desktop
// wrote only "double free or corruption (out)" a second into every render). Frames are
// module(+offset): the AppImage's binaries have no symbols, addr2line on the same build names
// them. Only async-signal-safe calls apart from backtrace(), which is called once at install so
// that libgcc's unwinder is loaded before a crash.
static void WriteStderr(const char* text)
{
  [[maybe_unused]] const ssize_t written = write(STDERR_FILENO, text, std::strlen(text));
}

static void OnCrashSignal(int sig)
{
  const char* name = "SIGFPE";
  if (sig == SIGABRT)
    name = "SIGABRT";
  else if (sig == SIGSEGV)
    name = "SIGSEGV";
  else if (sig == SIGBUS)
    name = "SIGBUS";
  else if (sig == SIGILL)
    name = "SIGILL";
  char thread_name[17] = {};
  prctl(PR_GET_NAME, thread_name, 0, 0, 0);
  WriteStderr("\nDolphin crashed: ");
  WriteStderr(name);
  WriteStderr(" in thread \"");
  WriteStderr(thread_name);
  WriteStderr("\"; stack:\n");
  void* frames[64];
  const int count = backtrace(frames, 64);
  backtrace_symbols_fd(frames, count, STDERR_FILENO);
  WriteStderr("(end of stack)\n");
  // SA_RESETHAND put the default action back: the signal now does what it would have done.
  raise(sig);
}

static void InstallCrashStack()
{
  void* warm_up[1];
  backtrace(warm_up, 1);
  struct sigaction sa{};
  sa.sa_handler = &OnCrashSignal;
  sa.sa_flags = SA_RESETHAND | SA_NODEFER;
  sigemptyset(&sa.sa_mask);
  for (const int sig : {SIGABRT, SIGSEGV, SIGBUS, SIGILL, SIGFPE})
    sigaction(sig, &sa, nullptr);
}
#endif

#ifdef _WIN32
#define main app_main
#endif

int main(int argc, char* argv[])
{
#ifdef _WIN32
  const HANDLE stdout_handle = ::GetStdHandle(STD_OUTPUT_HANDLE);
  const HANDLE stderr_handle = ::GetStdHandle(STD_ERROR_HANDLE);

  const bool is_invalid_stdout_handle =
      stdout_handle == nullptr || stdout_handle == INVALID_HANDLE_VALUE;
  const bool is_invalid_stderr_handle =
      stderr_handle == nullptr || stderr_handle == INVALID_HANDLE_VALUE;

  // If we already have a console don't try to use one from our parent. This happens when running
  // Dolphin using `Git Bash`.
  if (is_invalid_stdout_handle && is_invalid_stderr_handle)
  {
    // See if the parent process has a console we can use (which happens when Dolphin is launched
    // via `Command Prompt` or `PowerShell`). If this fails Dolphin was probably launched via the
    // GUI, in which case we don't want a console anyway.
    const bool attached_to_parent_console = AttachConsole(ATTACH_PARENT_PROCESS) != FALSE;
    if (attached_to_parent_console)
    {
      static_cast<void>(freopen("CONOUT$", "w", stdout));
      static_cast<void>(freopen("CONOUT$", "w", stderr));
    }
  }
#endif

#ifdef __APPLE__
  // On macOS, a command line option matching the format "-psn_X_XXXXXX" is passed when
  // the application is launched for the first time. This is to set the "ProcessSerialNumber",
  // something used by the legacy Process Manager from Carbon. optparse will fail if it finds
  // this as it isn't a valid Dolphin command line option, so pretend like it doesn't exist
  // if found.
  if (strncmp(argv[argc - 1], "-psn", 4) == 0)
  {
    argc--;
  }
#endif

#ifdef DOLPHIN_LINUX_CRASH_STACK
  // (First thing: MemTools' fastmem handler, installed at boot, passes the faults it does not
  // handle on to this one.)
  InstallCrashStack();
#endif

#ifdef __linux__
  // Qt 6.3+ has a bug which causes mouse inputs to not be registered in our XInput2 code.
  // If we define QT_XCB_NO_XI2, Qt's xcb platform plugin no longer initializes its XInput
  // code, which makes mouse inputs work again.
  // For more information: https://bugs.dolphin-emu.org/issues/12913
#if (QT_VERSION >= QT_VERSION_CHECK(6, 3, 0))
  setenv("QT_XCB_NO_XI2", "1", true);
#endif
  // Dolphin currently doesn't work on Wayland (Only the UI does, games do not launch.) This makes
  // XCB the default and forces it on if the platform is specified to be wayland, to prevent this
  // from happening.
  // For more information: https://bugs.dolphin-emu.org/issues/11807
  const char* current_qt_platform = getenv("QT_QPA_PLATFORM");
  const bool replace_qt_platform = current_qt_platform != nullptr &&
                                   Common::CaseInsensitiveContains(current_qt_platform, "wayland");
  setenv("QT_QPA_PLATFORM", "xcb", replace_qt_platform);
#endif

  QCoreApplication::setOrganizationName(QStringLiteral("Dolphin Emulator"));
  QCoreApplication::setOrganizationDomain(QStringLiteral("dolphin-emu.org"));
  QCoreApplication::setApplicationName(QStringLiteral("dolphin-emu"));

  // QApplication will parse arguments and remove any it recognizes as targeting Qt
  QApplication app(argc, argv);

  auto parser = CommandLineParse::CreateParser(CommandLineParse::ParserOptions::IncludeGUIOptions);
  const optparse::Values& options = CommandLineParse::ParseArguments(parser.get(), argc, argv);
  const std::vector<std::string> args = parser->args();

#ifdef _WIN32
  QtUtils::InstallWindowDecorationFilter(&app);

  FreeConsole();
#endif

  UICommon::SetUserDirectory(static_cast<const char*>(options.get("user")));
  UICommon::CreateDirectories();
  UICommon::Init();
  Resources::Init();
  Settings::Instance().SetBatchModeEnabled(options.is_set("batch"));
  Settings::Instance().SetRenderOnly(options.is_set("batch") && options.is_set("render"));
#ifdef __APPLE__
  // (No window at all: no Dock icon either.)
  if (Settings::Instance().IsRenderOnly())
    Common::HideFromDock();
#endif

  // Hook up alerts from core
  Common::RegisterMsgAlertHandler(QtMsgAlertHandler);

  // Hook up translations
  Translation::Initialize();

  // Whenever the event loop is about to go to sleep, dispatch the jobs
  // queued in the Core first.
  QObject::connect(QAbstractEventDispatcher::instance(), &QAbstractEventDispatcher::aboutToBlock,
                   &app, [] { Core::HostDispatchJobs(Core::System::GetInstance()); });

  std::optional<std::string> save_state_path;
  if (options.is_set("save_state"))
  {
    save_state_path = static_cast<const char*>(options.get("save_state"));
  }

  std::unique_ptr<BootParameters> boot;
  bool game_specified = false;
  if (options.is_set("exec"))
  {
    const std::list<std::string> paths_list = options.all("exec");
    const std::vector<std::string> paths{std::make_move_iterator(std::begin(paths_list)),
                                         std::make_move_iterator(std::end(paths_list))};
    boot = BootParameters::GenerateFromFile(
        paths, BootSessionData(save_state_path, DeleteSavestateAfterBoot::No));
    game_specified = true;
  }
  else if (options.is_set("nand_title"))
  {
    const std::string hex_string = static_cast<const char*>(options.get("nand_title"));
    if (hex_string.length() == 16)
    {
      const u64 title_id = std::stoull(hex_string, nullptr, 16);
      boot = std::make_unique<BootParameters>(BootParameters::NANDTitle{title_id});
    }
    else
    {
      ModalMessageBox::critical(nullptr, QObject::tr("Error"), QObject::tr("Invalid title ID."));
    }
    game_specified = true;
  }
  else if (!args.empty())
  {
    boot = BootParameters::GenerateFromFile(
        args.front(), BootSessionData(save_state_path, DeleteSavestateAfterBoot::No));
    game_specified = true;
  }

  int retval;

  if (save_state_path && !game_specified)
  {
    ModalMessageBox::critical(
        nullptr, QObject::tr("Error"),
        QObject::tr("A save state cannot be loaded without specifying a game to launch."));
    retval = 1;
  }
  else if (Settings::Instance().IsBatchModeEnabled() && !game_specified)
  {
    ModalMessageBox::critical(
        nullptr, QObject::tr("Error"),
        QObject::tr("Batch mode cannot be used without specifying a game to launch."));
    retval = 1;
  }
  else if (!boot && (Settings::Instance().IsBatchModeEnabled() || save_state_path))
  {
    // A game to launch was specified, but it was invalid.
    // An error has already been shown by code above, so exit without showing another error.
    retval = 1;
  }
  else
  {
    DolphinAnalytics::Instance().ReportDolphinStart("qt");

    Settings::Instance().InitDefaultPalette();
    Settings::Instance().ApplyStyle();

    // Copied while options.get's value lives: a pointer into it dangled after this statement.
    if (std::string room = static_cast<const char*>(options.get("mods_room")); !room.empty())
      Online::ModsRoom::SetCommandLine(std::move(room));
    if (std::string watch = static_cast<const char*>(options.get("machine_watch")); !watch.empty())
      Machine::SetWatchCommandLine(std::move(watch));
    // Replays (the launcher's playback Dolphin): what to play, from the comm file.
    if (options.is_set("replay_comm"))
      Gprb::Replay::Playback::SetCommFile(static_cast<const char*>(options.get("replay_comm")));

    // Started before the main window exists so MainWindow can skip interactive startup prompts
    // (the update check) when running under the harness.
    if (const std::optional<u16> harness_port =
            Harness::ResolvePort(static_cast<const char*>(options.get("harness_port"))))
    {
      Harness::HostCallbacks callbacks;
      callbacks.frontend_name = "DolphinQt";
      // Harness netplay drives NetPlayServer/NetPlayClient headlessly; in the Qt UI use the
      // NetPlay dialog instead.
      callbacks.supports_netplay = false;
      callbacks.request_quit = [] {
        Core::Stop(Core::System::GetInstance());
        QApplication::exit(0);
      };
      if (!Harness::Start(*harness_port, std::move(callbacks)))
      {
        // No message box: nobody is there to click it.
        fprintf(stderr, "Failed to start the harness server on port %u\n", *harness_port);
        UICommon::Shutdown();
        return 1;
      }
    }

    // After the harness's crash reporter (this one chains to it), before the main window.
    CrashReporter::Install();

    // Before the main window: its constructor runs before the event loop and can hang too.
    HangWatchdog hang_watchdog;

    MainWindow win{Core::System::GetInstance(), std::move(boot),
                   static_cast<const char*>(options.get("movie"))};
    if (options.is_set("controllers"))
      win.ShowControllersOnly();

#if defined(USE_ANALYTICS) && USE_ANALYTICS
    if (!Config::Get(Config::MAIN_ANALYTICS_PERMISSION_ASKED))
      {
        QMessageBox firstboot_prompt(&win);
        firstboot_prompt.setIcon(QMessageBox::Information);
        firstboot_prompt.setWindowTitle(QObject::tr("First Boot Prompt"));
        firstboot_prompt.setText(
            QObject::tr("New installation detected; read below for setup tips!"));
        firstboot_prompt.setInformativeText(QObject::tr(
            "If you are on modern hardware, we recommend setting Ubershaders "
            "to either Hybrid or Exclusive mode in Graphics > General for a "
            "stutter-free experience while playing. \n\n"
            "Select your Brawl ISO using the button below to allow the mod to load properly. \n"
            "You can also set this path later in Config > Paths.\n\n"
            "Thank you for playing!"));
        QAbstractButton* pButtonYes = firstboot_prompt.addButton(QObject::tr("Select ISO"), QMessageBox::YesRole);
        firstboot_prompt.addButton(QObject::tr("Skip"), QMessageBox::NoRole);

        firstboot_prompt.exec();

        if (firstboot_prompt.clickedButton() == pButtonYes)
        {
          PathPane path_pane;
          path_pane.BrowseDefaultGame();
        }

    }
#endif
#if defined(USE_ANALYTICS) && USE_ANALYTICS
      if (!Config::Get(Config::MAIN_ANALYTICS_PERMISSION_ASKED))
    {
      // To ensure that the analytics prompt appears aligned with the center of the main window,
      // the dialog is only shown after the application is ready, as only then it is guaranteed that
      // the main window has been placed in its final position.
      auto* const connection_context = new QObject(&win);
      QObject::connect(qApp, &QGuiApplication::applicationStateChanged, connection_context,
                       [connection_context, &win](const Qt::ApplicationState state) {
                         if (state != Qt::ApplicationState::ApplicationActive)
                           return;

                         // Severe the connection after the first run.
                         delete connection_context;

                         ShowAnalyticsPrompt(&win);
                       });
    }
#endif

    // Dolphin's own auto-updater is not started: it would offer official Dolphin builds over this
    // fork. Our update channel plugs in at MainWindow::CheckForUpdatesAuto.

    retval = app.exec();
    hang_watchdog.Stop();
    Harness::Shutdown();
  }
  Gprb::Replay::Playback::Shutdown();

  Core::Shutdown(Core::System::GetInstance());
  UICommon::Shutdown();
  Host::GetInstance()->deleteLater();

  return retval;
}

#ifdef _WIN32
int WINAPI wWinMain(_In_ HINSTANCE, _In_opt_ HINSTANCE, _In_ LPWSTR, _In_ int)
{
  std::vector<std::string> args = Common::CommandLineToUtf8Argv(GetCommandLineW());
  if (args.size() > 1 && args[1] == HangWatchdog::DUMP_HELPER_SWITCH)
    return HangWatchdog::RunDumpHelper(args);
  const int argc = static_cast<int>(args.size());
  std::vector<char*> argv(args.size());
  for (size_t i = 0; i < args.size(); ++i)
    argv[i] = args[i].data();

  return main(argc, argv.data());
}

#undef main
#endif
