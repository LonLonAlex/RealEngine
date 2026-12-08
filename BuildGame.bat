@echo off
setlocal
title RealEngine Game Builder
powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File "%~dp0BuildGame.ps1"
set "RESULT=%ERRORLEVEL%"
echo.
if not "%RESULT%"=="0" (
    echo Game build did not complete successfully.
) else (
    echo Game build finished.
)
pause
exit /b %RESULT%
