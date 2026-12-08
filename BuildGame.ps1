$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$compiler = Join-Path $root "realengine-compiler.exe"
$runtime = Join-Path $root "realengine-runtime.exe"

try {
    if (-not (Test-Path -LiteralPath $compiler -PathType Leaf)) {
        throw "realengine-compiler.exe not found. Extract the complete RealEngine-windows-x64 artifact into one folder."
    }
    if (-not (Test-Path -LiteralPath $runtime -PathType Leaf)) {
        throw "realengine-runtime.exe not found. Extract the complete RealEngine-windows-x64 artifact into one folder."
    }

    Add-Type -AssemblyName System.Windows.Forms
    $open = New-Object System.Windows.Forms.OpenFileDialog
    $open.Title = "Choose a Roblox place or model"
    $open.Filter = "Roblox files (*.rbxl;*.rbxlx;*.rbxm;*.rbxmx)|*.rbxl;*.rbxlx;*.rbxm;*.rbxmx|All files (*.*)|*.*"
    $open.Multiselect = $false
    if ($open.ShowDialog() -ne [System.Windows.Forms.DialogResult]::OK) {
        Write-Host "Build cancelled."
        exit 2
    }

    $save = New-Object System.Windows.Forms.SaveFileDialog
    $save.Title = "Save standalone Windows game"
    $save.Filter = "Windows executable (*.exe)|*.exe"
    $save.FileName = [IO.Path]::GetFileNameWithoutExtension($open.FileName) + ".exe"
    if ($save.ShowDialog() -ne [System.Windows.Forms.DialogResult]::OK) {
        Write-Host "Build cancelled."
        exit 2
    }

    Write-Host ""
    Write-Host "Optional: enter a Roblox username to embed that account's 3D avatar and accessories."
    Write-Host "The username is only used during compilation. Avatar 3D returns a static mesh, not Roblox skeleton animations."
    $avatarUsername = Read-Host "Roblox username (leave blank to use the fallback R6 avatar)"
    if (-not [string]::IsNullOrWhiteSpace($avatarUsername)) {
        $env:RE_ROBLOX_USERNAME = $avatarUsername.Trim()
    } else {
        Remove-Item Env:RE_ROBLOX_USERNAME -ErrorAction SilentlyContinue
    }

    Write-Host ""
    Write-Host "Roblox asset downloads need an Open Cloud key with legacy-asset:manage and access to the assets."
    Write-Host "For a 3D avatar, also enable thumbnail:read (Thumbnails → Read) on the same key."
    Write-Host "Paste the key below. Input is hidden and the key is not written to the project or EXE."
    $secureKey = Read-Host "Roblox Open Cloud API key (press Enter to skip avatar and texture downloads)" -AsSecureString
    $pointer = [IntPtr]::Zero
    try {
        if ($secureKey.Length -gt 0) {
            $pointer = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($secureKey)
            $env:RE_ASSET_API_KEY = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($pointer)
        } else {
            Remove-Item Env:RE_ASSET_API_KEY -ErrorAction SilentlyContinue
        }

        $arguments = @(
            "build",
            $open.FileName,
            "--runtime", $runtime,
            "--output", $save.FileName
        )
        Write-Host ""
        Write-Host "Compiling $($open.FileName)..."
        & $compiler @arguments
        $result = $LASTEXITCODE
        if ($result -ne 0) {
            throw "Compiler exited with code $result."
        }
        Write-Host ""
        Write-Host "Game created: $($save.FileName)"
    }
    finally {
        Remove-Item Env:RE_ASSET_API_KEY -ErrorAction SilentlyContinue
        Remove-Item Env:RE_ROBLOX_USERNAME -ErrorAction SilentlyContinue
        if ($pointer -ne [IntPtr]::Zero) {
            [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($pointer)
        }
        if ($secureKey) { $secureKey.Dispose() }
    }
}
catch {
    Write-Host ""
    Write-Host "BUILD FAILED: $($_.Exception.Message)" -ForegroundColor Red
    exit 1
}
