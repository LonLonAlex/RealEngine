# RBX2EXE

RBX2EXE is a Windows-first offline place importer and standalone scene runtime.

## Current MVP

- Opens local Roblox place files: \`.rbxl\` and \`.rbxlx\`.
- Uses the open-source \`rbx-dom\` serializers to decode Roblox place data.
- Extracts basic BasePart data: name, class, position, size, color, transparency, Anchored and CanCollide.
- Builds a portable Windows executable by copying the RBX2EXE runtime and appending a serialized scene package.
- The resulting EXE contains its scene data and does not require Roblox Player or an internet connection.
- Includes a basic 3D free-fly scene viewer.

## Important limitations

This is the first runtime milestone, not a complete replacement for Roblox Engine. Luau scripts are detected but not executed yet. Meshes, unions, terrain voxels, part rotations, textures, decals, advanced materials, character controllers, physics simulation, networking and Roblox services are not implemented yet. Unsupported geometry is currently represented by simple boxes.

Do not use this MVP as a claim of full Roblox game compatibility. The runtime and supported Roblox APIs will be expanded in later milestones.

## Build locally

Install the stable Rust toolchain, then run:

\`\`\`powershell
cargo build --release
\`\`\`

The Windows executable is written to \`target/release/RBX2EXE.exe\`.

## Controls in a packaged scene

- WASD: move the free camera
- Space / Left Ctrl: move up and down
- Left Shift: move faster
- Hold right mouse button: look around
- Esc: close the runtime

## Build artifact

Pushing to \`main\` triggers the Windows GitHub Actions workflow. It builds the standalone RBX2EXE compiler application and uploads \`RBX2EXE-Windows\` as a workflow artifact.
