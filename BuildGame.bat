@echo off
setlocal
title RealEngine Game Builder

set "RE_COMPILER=%~dp0realengine-compiler.exe"
set "RE_RUNTIME=%~dp0realengine-runtime.exe"

if not exist "%RE_COMPILER%" (
    echo ERROR: realengine-compiler.exe was not found.
    echo Extract every file from the GitHub Actions artifact into one folder.
    pause
    exit /b 1
)

if not exist "%RE_RUNTIME%" (
    echo ERROR: realengine-runtime.exe was not found.
    echo Extract every file from the GitHub Actions artifact into one folder.
    pause
    exit /b 1
)

powershell -NoProfile -STA -ExecutionPolicy Bypass -Command ^
  "Add-Type -AssemblyName System.Windows.Forms; $open = New-Object System.Windows.Forms.OpenFileDialog; $open.Title = 'Select Roblox place or model'; $open.Filter = 'Roblox files (*.rbxl;*.rbxlx;*.rbxm;*.rbxmx)|*.rbxl;*.rbxlx;*.rbxm;*.rbxmx|All files (*.*)|*.*'; if ($open.ShowDialog() -ne 'OK') { exit 2 }; $save = New-Object System.Windows.Forms.SaveFileDialog; $save.Title = 'Save standalone game EXE'; $save.Filter = 'Windows executable (*.exe)|*.exe'; $save.FileName = 'Game.exe'; if ($save.ShowDialog() -ne 'OK') { exit 2 }; & $env:RE_COMPILER build $open.FileName --runtime $env:RE_RUNTIME --output $save.FileName; exit $LASTEXITCODE"

if errorlevel 1 (
    echo.
    echo Build was cancelled or failed. Check the compiler output above.
    pause
    exit /b 1
)

echo.
echo Standalone game EXE created successfully.
pause
