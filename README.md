# RBX2EXE

RBX2EXE is being rebuilt around a native Windows game runtime instead of the
previous Rust scene-preview prototype.

## Engine architecture

- Native host and renderer: C++17 / OpenGL.
- Game scripting: the real open-source Luau VM and compiler embedded in the engine.
- Scene model: Roblox-style DataModel, Instances, services, signals and properties.
- Runtime systems: character controller, physics, GUI, scheduler, lighting, audio and
  standalone player.
- Export: a standalone Windows player with the place and project assets packed into
  one EXE. The exported game does not need Roblox Player or an internet connection
  for files that are included in the export.

The engine is connected as the engine/ Git submodule from
https://github.com/fak3Conde/CondeCodeStudio. It is MIT-licensed; see engine/LICENSE
after initializing submodules. RBX2EXE keeps the upstream attribution and
third-party notices.

## Current import path

- .rbxlx: imported by the engine's Roblox XML DataModel importer.
- .rbxl: converted to .rbxlx by the companion RBX2RBXLX.exe tool, then passed
  through the same importer.
- .ccsplace: native engine project format.

The binary converter uses the open-source github.com/robloxapi/rbxfile parser.
It does not execute Roblox code during conversion.

### Roblox account sign-in

RBX2EXE supports official Roblox OAuth sign-in from **Settings → Roblox**.
Register a **public OAuth application** in the Roblox Creator Dashboard and add
this exact redirect URL:

    http://localhost:47231/oauth/callback

Enable the `openid` and `profile` scopes, then paste the app's Client ID into
Settings → Roblox. Choose the PKCE/public-client flow; do not put a Client Secret
inside the desktop app. Click **Login with Roblox** to sign in on Roblox's own
website. RBX2EXE stores the linked profile locally; it does not ask for or store
your Roblox password or browser cookies.

Roblox currently requires an ID-verified account to register and publish OAuth
applications. OAuth registration and scope availability are controlled by
Roblox. Account sign-in identifies the Roblox user; it does not by itself
replace the Open Cloud API key used by the current asset downloader.

### Roblox cloud textures and images

Roblox places usually store image and texture content as cloud asset IDs rather
than embedding the image bytes in the place file. To download supported assets
that your Roblox account or API key is allowed to access, create a Roblox Open
Cloud API key with the **legacy-asset:manage** permission, then set the key as a
Windows user environment variable before launching RBX2EXE:

    [Environment]::SetEnvironmentVariable("RBX2EXE_ROBLOX_API_KEY", "YOUR_KEY", "User")

Close and restart RBX2EXE after setting it. The converter reads the key from its
environment and reports downloaded or unavailable assets in the Output panel.
Never paste the API key into the repository or send it in chat. Assets that the
key cannot access, and Roblox classes or mesh formats not yet implemented by
the renderer, still require separate support.

## Important compatibility limits

This is a real Luau-based runtime, but it is not the proprietary Roblox Engine.
Import fidelity depends on the properties and classes implemented by the engine.
Some Roblox classes, services, mesh formats, avatar features and APIs are not
implemented or are approximated. In particular, Roblox cloud asset IDs are not
automatically guaranteed to be available offline: assets must be present in the
project's local Assets/ folder and included when exporting. Build-time asset
collection and broader Roblox asset conversion remain active development work.

Do not assume every arbitrary Roblox experience will run unchanged. The goal is to
increase compatibility against real .rbxl / .rbxlx projects through explicit
importers, Luau API coverage, asset collection and tests.

## Build on Windows

Requirements:
- Windows 10/11 x64.
- Visual Studio 2022 or newer with Desktop development with C++.
- CMake, Git and Go 1.22+.

Clone with submodules:

    git clone --recurse-submodules https://github.com/LonLonAlex/RealEngine.git
    cd RealEngine
    powershell -ExecutionPolicy Bypass -File .\build.ps1

The build produces:
- build/bin/Release/RBX2EXE.exe — compiler/editor.
- build/bin/Release/CondeCodePlayer.exe — standalone player used by Export Game.
- build/bin/Release/RBX2RBXLX.exe — binary .rbxl converter.

Keep the player and converter beside RBX2EXE.exe. The GitHub Actions artifact
contains all three executables.

## Tests

GitHub Actions builds and runs the Luau, Roblox XML importer, character, API,
physics and core test suites on Windows.
