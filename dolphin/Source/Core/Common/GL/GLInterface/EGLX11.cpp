// Copyright 2014 Dolphin Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include "Common/GL/GLInterface/EGLX11.h"

#include <string>

#include "Common/Logging/Log.h"

GLContextEGLX11::~GLContextEGLX11()
{
  // The context must be destroyed before the window.
  DestroyWindowSurface();
  DestroyContext();
  m_render_window.reset();
}

bool GLContextEGLX11::IsHeadless() const
{
  return m_wsi.render_surface == nullptr;
}

void GLContextEGLX11::Update()
{
  if (!m_render_window)
    return;
  m_render_window->UpdateDimensions();
  m_backbuffer_width = m_render_window->GetWidth();
  m_backbuffer_height = m_render_window->GetHeight();
}

EGLDisplay GLContextEGLX11::OpenEGLDisplay()
{
  // Name the X11 platform rather than let eglGetDisplay guess it from the pointer. NVIDIA's EGL
  // guesses Wayland when WAYLAND_DISPLAY is set (any Wayland desktop, though Qt runs on xcb) and
  // its egl-wayland2 then reads our X Display as a wl_display and crashes at boot (bug report
  // #712, Nobara KDE Wayland, RTX 40 laptop).
  const char* client_extensions = eglQueryString(EGL_NO_DISPLAY, EGL_EXTENSIONS);
  if (client_extensions)
  {
    const std::string extensions = std::string(" ") + client_extensions + " ";
    const auto has = [&](const char* name) {
      return extensions.find(std::string(" ") + name + " ") != std::string::npos;
    };
    const auto get_platform_display = reinterpret_cast<PFNEGLGETPLATFORMDISPLAYEXTPROC>(
        eglGetProcAddress("eglGetPlatformDisplayEXT"));
    if (get_platform_display &&
        (has("EGL_EXT_platform_x11") || has("EGL_KHR_platform_x11")))
    {
      const EGLDisplay display =
          get_platform_display(EGL_PLATFORM_X11_EXT, m_wsi.display_connection, nullptr);
      if (display != EGL_NO_DISPLAY)
        return display;
      WARN_LOG_FMT(VIDEO, "eglGetPlatformDisplayEXT(X11) failed (0x{:x}), trying eglGetDisplay",
                   eglGetError());
    }
  }
  return eglGetDisplay(static_cast<Display*>(m_wsi.display_connection));
}

EGLNativeWindowType GLContextEGLX11::GetEGLNativeWindow(EGLConfig config)
{
  EGLint vid;
  eglGetConfigAttrib(m_egl_display, config, EGL_NATIVE_VISUAL_ID, &vid);

  XVisualInfo visTemplate = {};
  visTemplate.visualid = vid;

  int nVisuals;
  XVisualInfo* vi = XGetVisualInfo(static_cast<Display*>(m_wsi.display_connection), VisualIDMask,
                                   &visTemplate, &nVisuals);

  if (m_render_window)
    m_render_window.reset();

  m_render_window = GLX11Window::Create(static_cast<Display*>(m_wsi.display_connection),
                                        reinterpret_cast<Window>(m_wsi.render_surface), vi);
  m_backbuffer_width = m_render_window->GetWidth();
  m_backbuffer_height = m_render_window->GetHeight();

  XFree(vi);

  return reinterpret_cast<EGLNativeWindowType>(m_render_window->GetWindow());
}
