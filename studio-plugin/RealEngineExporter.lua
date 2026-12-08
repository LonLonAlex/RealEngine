-- RealEngine Workspace Exporter
-- Exports the current Studio project's editable content as a Roblox model
-- that RealEngine can import. This does NOT compile a standalone EXE.

assert(plugin, "RealEngine Workspace Exporter must run as a Studio plugin")

local Selection = game:GetService("Selection")

local EXPORT_SERVICES = {
    game:GetService("Workspace"),
    game:GetService("ReplicatedStorage"),
    game:GetService("ServerStorage"),
    game:GetService("ServerScriptService"),
    game:GetService("StarterGui"),
    game:GetService("StarterPack"),
    game:GetService("StarterPlayer"),
    game:GetService("Lighting"),
    game:GetService("SoundService"),
    game:GetService("Teams"),
}

local toolbar = plugin:CreateToolbar("RealEngine")
local exportButton = toolbar:CreateButton(
    "ExportForRealEngine",
    "Export editable place content as an .rbxm model for RealEngine",
    "rbxassetid://14978048121"
)
exportButton.ClickableWhenViewportHidden = true

local busy = false

local function collectExportRoots()
    local roots = {}
    local skipped = 0

    for _, service in ipairs(EXPORT_SERVICES) do
        for _, child in ipairs(service:GetChildren()) do
            if child.Archivable then
                table.insert(roots, child)
            else
                skipped += 1
            end
        end
    end

    return roots, skipped
end

exportButton.Click:Connect(function()
    if busy then
        return
    end
    busy = true

    local originalSelection = Selection:Get()
    local exportRoots, skipped = collectExportRoots()

    if #exportRoots == 0 then
        busy = false
        warn("[RealEngine] Nothing to export. The supported services contain no archivable top-level objects.")
        return
    end

    local setSelectionOk, setSelectionError = pcall(function()
        Selection:Set(exportRoots)
    end)

    if not setSelectionOk then
        pcall(function()
            Selection:Set(originalSelection)
        end)
        busy = false
        warn("[RealEngine] Could not select export roots: " .. tostring(setSelectionError))
        return
    end

    local saveOk, saved = pcall(function()
        return plugin:PromptSaveSelectionAsync("RealEngine_Export.rbxm")
    end)

    local restoreOk, restoreError = pcall(function()
        Selection:Set(originalSelection)
    end)

    busy = false

    if not restoreOk then
        warn("[RealEngine] Export finished, but the previous Studio selection could not be restored: " .. tostring(restoreError))
    end

    if not saveOk then
        warn("[RealEngine] Export failed: " .. tostring(saved))
        return
    end

    if saved then
        print(string.format(
            "[RealEngine] Export saved. Roots: %d; skipped non-archivable roots: %d. In RealEngine choose Import Roblox Place and select RealEngine_Export.rbxm.",
            #exportRoots,
            skipped
        ))
    else
        print("[RealEngine] Export cancelled.")
    end
end)

print("[RealEngine] Workspace Exporter loaded. Use Plugins > RealEngine > ExportForRealEngine.")
