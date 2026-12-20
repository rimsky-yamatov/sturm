@echo off
rem Starts Sturm on Windows 7 with a fixed-version WebView2 runtime (109) kept next to this file.
rem Put the extracted runtime in the "webview2" folder. See WINDOWS7.md.
set "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER=%~dp0webview2"
if not exist "%WEBVIEW2_BROWSER_EXECUTABLE_FOLDER%\msedgewebview2.exe" (
  echo WebView2 runtime 109 was not found in:
  echo   %WEBVIEW2_BROWSER_EXECUTABLE_FOLDER%
  echo Extract the fixed-version runtime there. See WINDOWS7.md.
  pause
  exit /b 1
)
start "" "%~dp0sturm.exe" %*
