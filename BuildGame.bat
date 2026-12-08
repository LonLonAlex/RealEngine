@echo off
setlocal
title RealEngine Game Builder

set "ROOT=%~dp0"
set "COMPILER=%ROOT%realengine-compiler.exe"
set "RUNTIME=%ROOT%realengine-runtime.exe"

echo ==========================================
echo          RealEngine Game Builder
echo ==========================================
echo.

if not exist "%COMPILER%" (
    echo ERROR: realengine-compiler.exe was not found.
    echo Extract all files from the GitHub Actions artifact into one folder.
    pause
    exit /b 1
)

if not exist "%RUNTIME%" (
    echo ERROR: realengine-runtime.exe was not found.
    echo Extract all files from the GitHub Actions artifact into one folder.
    pause
    exit /b 1
)

if "%~1"=="" (
    set /p "INPUT=Path to Roblox place/model (.rbxlx/.rbxl/.rbxm/.rbxmx): "
) else (
    set "INPUT=%~1"
)

if not exist "%INPUT%" (
    echo ERROR: input file not found: "%INPUT%"
    pause
    exit /b 1
)

set "OUTPUT=%CD%\Game.exe"
set /p "OUTPUT=Output EXE path [default: %CD%\Game.exe]: "
if "%OUTPUT%"=="" set "OUTPUT=%CD%\Game.exe"

echo.
echo Starting build...
"%COMPILER%" build "%INPUT%" --runtime "%RUNTIME%" --output "%OUTPUT%"
if errorlevel 1 (
    echo.
    echo BUILD FAILED. Read the errors above.
    pause
    exit /b 1
)

echo.
echo Game EXE successfully created:
echo "%OUTPUT%"
pause
