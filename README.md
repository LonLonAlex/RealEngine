# RBX2EXE

RBX2EXE is a Windows-first offline Roblox place importer and standalone scene runtime.

## Current runtime features

- Opens local Roblox place files: \`.rbxl\` and \`.rbxlx\`.
- Imports basic BasePart data and a spawn location.
- Generates a local blocky R15-style player avatar when a place does not contain a runtime character.
- Reads saved \`BodyColors\` values when present; otherwise uses the classic yellow/blue/green Roblox block palette.
- Third-person camera follows the player.
- WASD movement, Space jump, Shift sprint, right-mouse camera orbit.
- Basic collision against collidable imported parts and respawn after falling out of the map.
- Builds a portable Windows executable by appending the serialized scene to the runtime executable.
- The resulting EXE does not need Roblox Player or an internet connection.

## Player avatar compatibility

The normal Roblox player avatar is usually created by Roblox at runtime and is not included in an ordinary place file. This offline runtime therefore generates its own blocky R15-style avatar. The current build imports BodyColors when they are saved in the place.

Exact user avatar meshes, face decals, hair, hats, accessories, layered clothing, animations and HumanoidDescription asset downloads are not yet implemented. A place-provided StarterCharacter and all Roblox avatar API behavior are future compatibility work.

## Other limitations

Luau scripts are detected but not executed yet. Meshes, unions, terrain voxels, part rotations, textures, decals, advanced materials, full character controller, full Roblox physics, networking and Roblox services are not implemented. Unsupported geometry is currently represented by simple boxes.

## Build locally

Install the stable Rust toolchain, then run:

\`\`\`powershell
cargo build --release
\`\`\`

The Windows executable is written to \`target/release/RBX2EXE.exe\`.

## Controls

- WASD: move
- Space: jump
- Left Shift: sprint
- Hold right mouse button: orbit the third-person camera
- Esc: close the preview/runtime

## Build artifact

Pushing to \`main\` triggers the Windows GitHub Actions workflow. It builds the standalone RBX2EXE compiler application and uploads \`RBX2EXE-Windows\` as a workflow artifact.
