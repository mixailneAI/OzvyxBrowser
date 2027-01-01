@echo off
setlocal
pushd "%~dp0" || exit /b 1
set "APP=%CD%\target\debug\OzvyxBrowser.exe"
if not exist "%APP%" (
  echo Build first with Build.bat. >&2
  popd
  endlocal
  exit /b 1
)
start "" /D "%CD%" "%APP%"
popd
endlocal
