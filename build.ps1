param(
    [switch]$RunTests,
    [string]$Configuration = "Release"
)

$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

function Require-Command([string]$Name) {
    if (-not (Get-Command $Name -ErrorAction SilentlyContinue)) {
        throw "$Name is required but was not found in PATH."
    }
}

Require-Command git
Require-Command cmake
Require-Command go

Write-Host "[1/5] Initializing the engine submodule..."
git submodule update --init --recursive
if ($LASTEXITCODE -ne 0) { throw "Git submodule initialization failed." }

Write-Host "[2/5] Applying RBX2EXE integration patches..."
& powershell -NoProfile -ExecutionPolicy Bypass -File ".\scripts\patch-upstream.ps1"
if ($LASTEXITCODE -ne 0) { throw "Engine integration patching failed." }

Write-Host "[3/5] Building the .rbxl binary converter..."
New-Item -ItemType Directory -Force ".\build\bin\$Configuration" | Out-Null
Push-Location ".\tools\rbxl-converter"
try {
    go mod tidy
    if ($LASTEXITCODE -ne 0) { throw "Go dependency resolution failed." }
    go build -trimpath -ldflags="-s -w" -o "..\..\build\bin\$Configuration\RBX2RBXLX.exe" .
    if ($LASTEXITCODE -ne 0) { throw "RBXL converter build failed." }
} finally {
    Pop-Location
}

Write-Host "[4/5] Configuring CMake..."
cmake -S . -B build -A x64
if ($LASTEXITCODE -ne 0) { throw "CMake configuration failed." }

Write-Host "[5/5] Building RBX2EXE and the standalone player..."
cmake --build build --config $Configuration --target CondeCodeStudio CondeCodePlayer --parallel 2
if ($LASTEXITCODE -ne 0) { throw "C++ engine build failed." }

if ($RunTests) {
    $bin = Join-Path $PSScriptRoot "build\bin\$Configuration"
    $tests = @(
        "ccs_luau_tests.exe",
        "ccs_rbxlx_tests.exe",
        "ccs_character_tests.exe",
        "ccs_api_tests.exe",
        "ccs_physics_tests.exe"
    )
    foreach ($test in $tests) {
        Write-Host "Running $test..."
        & (Join-Path $bin $test)
        if ($LASTEXITCODE -ne 0) { throw "$test failed." }
    }
    & (Join-Path $bin "ccs_tests.exe") (Join-Path $PSScriptRoot "engine\sample_place.ccsplace")
    if ($LASTEXITCODE -ne 0) { throw "ccs_tests failed." }
}

Write-Host "Build complete:"
Write-Host "  build\bin\$Configuration\RBX2EXE.exe"
Write-Host "  build\bin\$Configuration\CondeCodePlayer.exe"
Write-Host "  build\bin\$Configuration\RBX2RBXLX.exe"
