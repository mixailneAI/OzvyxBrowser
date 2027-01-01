@echo off
setlocal
pushd "%~dp0" || exit /b 1
set "ROOT=%CD%"

if defined MINGW_BIN set "PATH=%MINGW_BIN%;%PATH%"

cargo +stable-x86_64-pc-windows-gnu build --locked
if errorlevel 1 goto :error

powershell -NoProfile -ExecutionPolicy Bypass -File "%ROOT%\scripts\stage-windows.ps1" -Root "%ROOT%" -Binary "%ROOT%\target\debug\OzvyxBrowser.exe" -Output "%ROOT%\target\debug" -GnuRuntime
if errorlevel 1 goto :error

echo Build OK. Run with Run.bat
popd
endlocal
exit /b 0

:error
popd
endlocal
exit /b 1
