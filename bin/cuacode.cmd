@echo off
setlocal EnableExtensions

for %%I in ("%~dp0..") do set "CUACODE_ROOT=%%~fI"
if not defined CUACODE_WORKER set "CUACODE_WORKER=%CUACODE_ROOT%\main.py"
if not defined CUACODE_PYTHON if exist "%CUACODE_ROOT%\.venv\Scripts\python.exe" set "CUACODE_PYTHON=%CUACODE_ROOT%\.venv\Scripts\python.exe"
if not defined CUACODE_CWD set "CUACODE_CWD=%CD%"

if /I "%~1"=="doctor" goto doctor
if /I "%~1"=="quik" goto quik
if /I "%~1"=="clovi" goto clovi_named

rem No frontend named, or arguments meant for the default one: Clovi.
if not exist "%CUACODE_ROOT%\rust\target\release\clovi.exe" (
  echo Clovi is not built.
  echo Run cargo build --release -p cuacode-clovi --bin clovi from "%CUACODE_ROOT%\rust".
  exit /b 1
)
"%CUACODE_ROOT%\rust\target\release\clovi.exe" %*
exit /b %ERRORLEVEL%

:clovi_named
if not exist "%CUACODE_ROOT%\rust\target\release\clovi.exe" (
  echo Clovi is not built.
  echo Run cargo build --release -p cuacode-clovi --bin clovi from "%CUACODE_ROOT%\rust".
  exit /b 1
)
rem %* would still hold the word clovi, and Clovi would send it as a message.
set "CLOVI_ARGS="
:clovi_args
shift
if "%~1"=="" goto clovi_run
set CLOVI_ARGS=%CLOVI_ARGS% %1
goto clovi_args
:clovi_run
"%CUACODE_ROOT%\rust\target\release\clovi.exe"%CLOVI_ARGS%
exit /b %ERRORLEVEL%

:quik
if not exist "%CUACODE_ROOT%\rust\target\release\quik.exe" (
  echo CuaCode's quik frontend is not built.
  echo Run cargo build --release -p cuacode-quik --bin quik from "%CUACODE_ROOT%\rust".
  exit /b 1
)
rem %* would still hold the word quik, and quik would send it as a message.
set "QUIK_ARGS="
:quik_args
shift
if "%~1"=="" goto quik_run
set QUIK_ARGS=%QUIK_ARGS% %1
goto quik_args
:quik_run
"%CUACODE_ROOT%\rust\target\release\quik.exe"%QUIK_ARGS%
exit /b %ERRORLEVEL%

:doctor
set "DOCTOR=%CUACODE_ROOT%\rust\target\release\cuacode-doctor.exe"
set "DOCTOR_NEXT=%CUACODE_ROOT%\rust\target\release\cuacode-doctor.next.exe"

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
"%DOCTOR%" %*
set "STATUS=%ERRORLEVEL%"
popd
exit /b %STATUS%
