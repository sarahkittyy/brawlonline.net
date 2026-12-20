; The launcher's installer script: .erb/scripts/installer.nsh as it is, plus the WebView2 runtime the
; launcher's window needs. electron-builder builds the rest from its own template and
; electron-builder.json (package.mjs).

!include "${__FILEDIR__}\..\..\..\.erb\scripts\installer.nsh"
!include LogicLib.nsh

; The WebView2 runtime (Evergreen), as Microsoft documents the check: a "pv" value that is set and not
; 0.0.0.0 under the runtime's client key, per machine (32-bit view: WOW6432Node on 64-bit Windows) or
; per user. Windows 11 has it; Windows 10 usually has it through Edge's updates.
!define WEBVIEW2_CLIENT_KEY "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
; Microsoft's Evergreen bootstrapper, carried in the installer (package.mjs downloads it from Microsoft
; and checks its signature; makensis gets its path in this variable). It is ~2 MB and downloads the
; runtime itself, so it needs the internet either way; carried, the installer needs no download
; plugin and starts the same signed program every time.
!define WEBVIEW2_BOOTSTRAPPER "$%PPO_WEBVIEW2_BOOTSTRAPPER%"

!ifndef BUILD_UNINSTALLER
  ; What the WebView2 step found, for the update's log once customInit has started it afresh.
  Var WebView2Found
!endif

; Sets VAR to the installed WebView2 runtime's version, or "" when there is none. Run while the
; registry view is still the 32-bit one (.onInit, before electron-builder's check64BitAndSetRegView).
!macro webView2Version VAR
  ClearErrors
  ReadRegStr ${VAR} HKLM "${WEBVIEW2_CLIENT_KEY}" "pv"
  ${If} ${VAR} == ""
  ${OrIf} ${VAR} == "0.0.0.0"
    ReadRegStr ${VAR} HKCU "${WEBVIEW2_CLIENT_KEY}" "pv"
  ${EndIf}
  ${If} ${VAR} == "0.0.0.0"
    StrCpy ${VAR} ""
  ${EndIf}
  ClearErrors
!macroend

; Before anything is installed or removed: without the runtime the new launcher could not open its
; window, so an update stops here and leaves the installed launcher as it is (it comes back on the
; old version and copies the update's log into main.log). A wizard install runs
; Microsoft's bootstrapper with its own progress window; a silent one (/S, an update) silently,
; an update under the banner the update shows anyway.
!macro ensureWebView2
  Push $R0
  Push $R1
  !insertmacro webView2Version $R0
  ${If} $R0 != ""
    StrCpy $WebView2Found "the WebView2 runtime $R0 is installed"
  ${Else}
    InitPluginsDir
    File "/oname=$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe" "${WEBVIEW2_BOOTSTRAPPER}"
    ${If} ${Silent}
      ${If} ${isUpdated}
        Banner::show "Updating ${PRODUCT_NAME}..."
      ${EndIf}
      ExecWait `"$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe" /silent /install` $R1
      ${If} ${isUpdated}
        Banner::destroy
      ${EndIf}
    ${Else}
      ExecWait `"$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe" /install` $R1
    ${EndIf}
    Delete "$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe"
    !insertmacro webView2Version $R0
    ${If} $R0 == ""
      !insertmacro updateLog "the WebView2 runtime is missing and its installer (exit code $R1) did not install it: stopped"
      MessageBox MB_OK|MB_ICONSTOP "${PRODUCT_NAME} needs the Microsoft Edge WebView2 Runtime, which could not be installed (code $R1). Install it from https://go.microsoft.com/fwlink/p/?LinkId=2124703 and run this installer again." /SD IDOK
      SetErrorLevel 2
      Quit
    ${EndIf}
    StrCpy $WebView2Found "the WebView2 runtime was missing: installed $R0 (its installer exited with $R1)"
  ${EndIf}
  Pop $R1
  Pop $R0
!macroend

; electron-builder's first step in .onInit, before its check that no other copy of the installer
; runs. Not in the elevated copy of a per-machine install (the outer installer did it), not when the
; uninstaller is written. A stuck copy of the installer is ended first (endStuckInstallers in
; .erb/scripts/installer.nsh, bug report #864).
!macro preInit
  !ifndef BUILD_UNINSTALLER
    ${IfNot} ${UAC_IsInnerInstance}
      !insertmacro endStuckInstallers
      !insertmacro ensureWebView2
    ${EndIf}
  !endif
!macroend

; Right after the launcher's files are unpacked (electron-builder's extractAppPackage.nsh).
!macro customFiles_x64
  ${If} $WebView2Found != ""
    !insertmacro updateLog "$WebView2Found"
  ${EndIf}
!macroend
