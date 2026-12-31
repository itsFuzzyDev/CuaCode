@echo off
rem What `cuacode` runs on Windows, as run.sh is everywhere else.
rem
rem An update can replace this file while it runs, and cmd.exe would go on from the
rem same place in the new one. So each line that starts a program also leaves, which
rem cmd.exe has read by then. A bare `exit /b` would say that all went well.
setlocal EnableExtensions

for %%I in ("%~dp0.") do set "CUACODE_ROOT=%%~fI"
if not defined CUACODE_WORKER set "CUACODE_WORKER=%CUACODE_ROOT%\main.py"
if not defined CUACODE_PYTHON if exist "%CUACODE_ROOT%\.venv\Scripts\python.exe" set "CUACODE_PYTHON=%CUACODE_ROOT%\.venv\Scripts\python.exe"
if not defined CUACODE_CWD set "CUACODE_CWD=%CD%"
set "RELEASE=%CUACODE_ROOT%\rust\target\release"

if /I "%~1"=="doctor" goto doctor

rem quik and fastrs are gone. An old doctor stops when it cannot build them, and leaves
rem their programs and an old Clovi or none. install.ps1 finishes that and removes them.
if exist "%RELEASE%\quik.exe" goto move
if exist "%RELEASE%\fastrs.exe" goto move

:names
if /I "%~1"=="quik" goto moved
if /I "%~1"=="fastrs" goto moved
if /I "%~1"=="clovi" goto named
if not exist "%RELEASE%\clovi.exe" goto missing
"%RELEASE%\clovi.exe" %* && exit /b 0 || exit /b 1

:moved
rem Clovi says so in the chat, where it can be read.
set "CUACODE_MOVED_FROM=%~1"
:named
if not exist "%RELEASE%\clovi.exe" goto missing
rem %* would still hold the name, and Clovi would send it as a message.
set "CLOVI_ARGS="
:args
shift
if "%~1"=="" goto run
set CLOVI_ARGS=%CLOVI_ARGS% %1
goto args
:run
"%RELEASE%\clovi.exe"%CLOVI_ARGS% && exit /b 0 || exit /b 1

:move
echo Clovi is now CuaCode's only screen in the terminal. Building it, which takes a few minutes once.
set "NO_VENV=--no-venv"
if exist "%CUACODE_ROOT%\.venv\Scripts\python.exe" set "NO_VENV="
powershell -NoProfile -ExecutionPolicy Bypass -File "%CUACODE_ROOT%\install.ps1" %NO_VENV%
goto names

:missing
echo Clovi is not built.
echo Run powershell -ExecutionPolicy Bypass -File "%CUACODE_ROOT%\install.ps1"
exit /b 1

:doctor
set "DOCTOR=%RELEASE%\cuacode-doctor.exe"
set "DOCTOR_NEXT=%RELEASE%\cuacode-doctor.next.exe"

if exist "%DOCTOR_NEXT%" (
  move /y "%DOCTOR_NEXT%" "%DOCTOR%" >nul 2>nul
  if errorlevel 1 (
    echo CuaCode doctor could not replace "%DOCTOR%".
    echo Close any other cuacode doctor process and try again.
    exit /b 1
  )
)

if not exist "%DOCTOR%" (
  echo CuaCode's doctor is not built.
  echo Run cargo build --release -p cuacode-rs --bin cuacode-doctor from "%CUACODE_ROOT%\rust".
  exit /b 1
)

pushd "%CUACODE_ROOT%" >nul
"%DOCTOR%" %* && (popd & exit /b 0) || (popd & exit /b 1)
