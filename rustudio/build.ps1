$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$rev = '560adf0084159505a94939c752dbe4f9b1ed5bae'
$root = Join-Path $PSScriptRoot '..'
Set-Location $root
if (!(Test-Path upstream)) {
    git init upstream
    git -C upstream fetch --depth 1 https://github.com/rustudio-org/rustudio.git $rev
    git -C upstream checkout --detach FETCH_HEAD
}
if ((Test-Path upstream/.git) -and ((git -C upstream rev-parse HEAD) -ne $rev)) { throw 'Unexpected upstream version' }
if (!(Test-Path upstream/.realengine-ready)) {
    python rustudio/prepare.py upstream
    New-Item upstream/.realengine-ready -ItemType File | Out-Null
} else {
    Copy-Item rustudio/main.rs upstream/crates/rustudio-player/src/main.rs
}
Push-Location upstream
try {
    cargo build --locked --release -p rustudio-player --bin rustudio-player
    cargo test --locked --release -p rustudio-player --bin rustudio-player package_round_trip
} finally { Pop-Location }
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item upstream/target/release/rustudio-player.exe dist/RBX2EXE.exe
Copy-Item upstream/LICENSE,README.md dist/
$test = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
New-Item -ItemType Directory $test | Out-Null
try {
    $src = Join-Path $test 'Проверка 1.rbxlx'
    $dst = Join-Path $test 'Игра 1.exe'
    '<roblox version="4"><Item class="Workspace" referent="RBX1"><Properties><string name="Name">Workspace</string></Properties></Item></roblox>' | Set-Content -Encoding utf8NoBOM $src
    $env:RUSTUDIO_OFFLINE = '1'
    foreach ($params in @("--export `"$src`" `"$dst`"", "--no-render `"$src`" --seconds 1")) {
        $p = Start-Process dist/RBX2EXE.exe -ArgumentList $params -PassThru
        if (!$p.WaitForExit(90000)) { $p.Kill(); throw "Timeout $params" }
        if ($p.ExitCode -ne 0) { throw "Failed $params" }
    }
    if ((Get-Item $dst).Length -le (Get-Item dist/RBX2EXE.exe).Length) { throw 'Missing payload' }
    Remove-Item -LiteralPath $src
    $game = Start-Process -FilePath $dst -ArgumentList '--check-package' -PassThru
    if (!$game.WaitForExit(90000)) { $game.Kill(); throw 'Game check timed out' }
    if ($game.ExitCode -ne 0) { throw 'Embedded place failed to load' }
} finally { Remove-Item -Recurse -Force $test }
