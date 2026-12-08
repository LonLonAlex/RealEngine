$ErrorActionPreference = "Stop"
$engine = Join-Path $PSScriptRoot "..\engine"
$editorPath = Join-Path $engine "src\editor\EditorApp.cpp"
$playerPath = Join-Path $engine "src\player\PlayerMain.cpp"
$importerPath = Join-Path $engine "src\core\RbxlxImporter.cpp"
$characterPath = Join-Path $engine "src\engine\Character.cpp"

if (-not (Test-Path $editorPath)) {
    throw "Engine submodule is missing. Run git submodule update --init --recursive."
}

$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

function Replace-Once([string]$Path, [string]$Old, [string]$New, [string]$Description) {
    $text = [System.IO.File]::ReadAllText($Path)
    if ($text.Contains($New)) { return }
    if (-not $text.Contains($Old)) {
        throw "Cannot apply '$Description': upstream source no longer matches expected context in $Path."
    }
    $text = $text.Replace($Old, $New)
    [System.IO.File]::WriteAllText($Path, $text, $utf8NoBom)
}

function Replace-Range([string]$Path, [string]$StartMarker, [string]$EndMarker,
                       [string]$NewBlock, [string]$AlreadyMarker, [string]$Description) {
    $text = [System.IO.File]::ReadAllText($Path)
    if ($text.Contains($AlreadyMarker)) { return }
    $start = $text.IndexOf($StartMarker, [System.StringComparison]::Ordinal)
    if ($start -lt 0) { throw "Cannot find start of '$Description' in $Path." }
    $finish = $text.IndexOf($EndMarker, $start, [System.StringComparison]::Ordinal)
    if ($finish -lt 0) { throw "Cannot find end of '$Description' in $Path." }
    $text = $text.Substring(0, $start) + $NewBlock + $text.Substring($finish)
    [System.IO.File]::WriteAllText($Path, $text, $utf8NoBom)
}

$oldFilter = @'
        save ? "CondeCode Place (*.ccsplace)\0*.ccsplace\0All (*.*)\0*.*\0"
             : "Places (*.ccsplace;*.rbxlx)\0*.ccsplace;*.rbxlx\0"
               "CondeCode Place (*.ccsplace)\0*.ccsplace\0"
               "Roblox XML Place (*.rbxlx)\0*.rbxlx\0All (*.*)\0*.*\0";
'@
$newFilter = @'
        save ? "CondeCode Place (*.ccsplace)\0*.ccsplace\0All (*.*)\0*.*\0"
             : "Places (*.ccsplace;*.rbxlx;*.rbxl)\0*.ccsplace;*.rbxlx;*.rbxl\0"
               "CondeCode Place (*.ccsplace)\0*.ccsplace\0"
               "Roblox XML Place (*.rbxlx)\0*.rbxlx\0"
               "Roblox Binary Place (*.rbxl)\0*.rbxl\0All (*.*)\0*.*\0";
'@
Replace-Once $editorPath $oldFilter $newFilter "RBXL file dialog filter"

$helper = @'
static bool ConvertBinaryRobloxPlace(const std::string& sourcePath,
                                     std::string& convertedPath,
                                     std::string* err) {
    char self[MAX_PATH] = {};
    DWORD selfLength = GetModuleFileNameA(nullptr, self, MAX_PATH);
    if (selfLength == 0 || selfLength >= MAX_PATH) {
        if (err) *err = "cannot locate RBX2EXE executable";
        return false;
    }

    std::string exeDir(self);
    size_t slash = exeDir.find_last_of("\\/");
    exeDir = slash == std::string::npos ? "." : exeDir.substr(0, slash);
    std::string converterPath = exeDir + "\\RBX2RBXLX.exe";
    if (!std::ifstream(converterPath, std::ios::binary).good()) {
        if (err) *err = "RBX2RBXLX.exe must be beside RBX2EXE.exe";
        return false;
    }

    char tempDir[MAX_PATH] = {};
    DWORD tempLength = GetTempPathA(MAX_PATH, tempDir);
    if (tempLength == 0 || tempLength >= MAX_PATH) {
        if (err) *err = "cannot create a temporary path for RBXL conversion";
        return false;
    }

    char tempName[MAX_PATH] = {};
    if (GetTempFileNameA(tempDir, "rbx", 0, tempName) == 0) {
        if (err) *err = "cannot create a temporary file for RBXL conversion";
        return false;
    }
    DeleteFileA(tempName);
    convertedPath = std::string(tempName) + ".rbxlx";

    std::string command = "\"" + converterPath + "\" \"" + sourcePath +
                          "\" \"" + convertedPath + "\"";
    std::vector<char> commandLine(command.begin(), command.end());
    commandLine.push_back('\0');

    STARTUPINFOA startup = {};
    startup.cb = sizeof(startup);
    PROCESS_INFORMATION process = {};
    BOOL started = CreateProcessA(
        converterPath.c_str(), commandLine.data(), nullptr, nullptr, FALSE,
        CREATE_NO_WINDOW, nullptr, exeDir.c_str(), &startup, &process);
    if (!started) {
        if (err) *err = "cannot start RBX2RBXLX.exe (Windows error " +
                        std::to_string(GetLastError()) + ")";
        DeleteFileA(convertedPath.c_str());
        return false;
    }

    WaitForSingleObject(process.hProcess, INFINITE);
    DWORD exitCode = 1;
    GetExitCodeProcess(process.hProcess, &exitCode);
    CloseHandle(process.hThread);
    CloseHandle(process.hProcess);

    if (exitCode != 0 ||
        !std::ifstream(convertedPath, std::ios::binary).good()) {
        if (err) *err = "RBX2RBXLX could not decode this binary place file";
        DeleteFileA(convertedPath.c_str());
        return false;
    }
    return true;
}

'@
$doOpenMarker = "void EditorApp::DoOpenPath(const std::string& path) {"
Replace-Once $editorPath $doOpenMarker ($helper + $doOpenMarker) "binary RBXL converter bridge"

$oldImportBlock = @'
    // Real Roblox place file? Import it (read-only; saving stays native).
    bool isRbxlx = path.size() > 6 &&
                   _stricmp(path.c_str() + path.size() - 6, ".rbxlx") == 0;
    if (isRbxlx) {
        RbxlxReport report;
        if (auto imported = ImportRbxlxFile(path, report, &err)) {
            ClearSelection();
            undo_.Clear();
            ResetEditHost();
            debugPhysics_ = false;
            debugPhysicsBinding_.Clear();
            game_ = imported;
            placePath_.clear(); // force Save As to the native format
            DetectProject("");
            outputLog_.push_back(
                {LuauHost::OutputEntry::Print,
                 "Imported " + path + " (" +
                     std::to_string(report.importedInstances) + " instances)"});
            AddToast("Imported " +
                     std::to_string(report.importedInstances) +
                     " instances from Roblox place");
            for (const std::string& w : report.warnings)
                outputLog_.push_back({LuauHost::OutputEntry::Warn,
                                      "import: " + w});
            if (!report.warnings.empty())
                AddToast(std::to_string(report.warnings.size()) +
                             " import warnings — see Output",
                         1);
        } else {
            outputLog_.push_back({LuauHost::OutputEntry::Error, err});
        }
        return;
    }
'@
$newImportBlock = @'
    // Real Roblox place files: XML imports directly; binary RBXL is converted
    // by the adjacent open-source helper and then passed to the same importer.
    bool isRbxl = path.size() >= 5 &&
                  _stricmp(path.c_str() + path.size() - 5, ".rbxl") == 0;
    bool isRbxlx = path.size() > 6 &&
                   _stricmp(path.c_str() + path.size() - 6, ".rbxlx") == 0;
    std::string importPath = path;
    if (isRbxl && !ConvertBinaryRobloxPlace(path, importPath, &err)) {
        outputLog_.push_back({LuauHost::OutputEntry::Error, err});
        AddToast("RBXL conversion failed — see Output", 2);
        return;
    }

    if (isRbxlx || isRbxl) {
        RbxlxReport report;
        auto imported = ImportRbxlxFile(importPath, report, &err);
        if (isRbxl)
            DeleteFileA(importPath.c_str());
        if (imported) {
            ClearSelection();
            undo_.Clear();
            ResetEditHost();
            debugPhysics_ = false;
            debugPhysicsBinding_.Clear();
            game_ = imported;
            placePath_.clear(); // force Save As to the native format
            DetectProject("");
            outputLog_.push_back(
                {LuauHost::OutputEntry::Print,
                 "Imported " + path + " (" +
                     std::to_string(report.importedInstances) + " instances)"});
            AddToast("Imported " +
                     std::to_string(report.importedInstances) +
                     " instances from Roblox place");
            for (const std::string& w : report.warnings)
                outputLog_.push_back({LuauHost::OutputEntry::Warn,
                                      "import: " + w});
            if (!report.warnings.empty())
                AddToast(std::to_string(report.warnings.size()) +
                             " import warnings — see Output",
                         1);
        } else {
            outputLog_.push_back({LuauHost::OutputEntry::Error, err});
            AddToast("Roblox place import failed — see Output", 2);
        }
        return;
    }
'@
Replace-Once $editorPath $oldImportBlock $newImportBlock "RBXL and RBXLX import path"

Replace-Once $editorPath 'glfwCreateWindow(1600, 900, "CondeCode Studio", nullptr, nullptr);' 'glfwCreateWindow(1600, 900, "RBX2EXE", nullptr, nullptr);' "editor window title"
Replace-Once $editorPath 'ImGui::Text("CondeCode Studio");' 'ImGui::Text("RBX2EXE");' "welcome title"

if (Test-Path $playerPath) {
    $playerText = [System.IO.File]::ReadAllText($playerPath)
    $playerText = $playerText.Replace("CondeCode Player", "RBX2EXE Player")
    [System.IO.File]::WriteAllText($playerPath, $playerText, $utf8NoBom)
}



# Preserve Roblox Content values instead of silently dropping them. This is
# essential for Decal/Texture/Image/Mesh asset references. Cloud IDs remain
# references until an authorized offline asset-pack step is run.
$oldStringValue = @'
    if (!std::strcmp(type, "string") || !std::strcmp(type, "ProtectedString") ||
        !std::strcmp(type, "BinaryString")) {
        if (pd.type == PropType::String)
            return Variant(std::string(node.text().as_string()));
        return Variant();
    }
'@
$newStringValue = @'
    if (!std::strcmp(type, "string") || !std::strcmp(type, "ProtectedString") ||
        !std::strcmp(type, "BinaryString")) {
        if (pd.type == PropType::String)
            return Variant(std::string(node.text().as_string()));
        return Variant();
    }
    if (!std::strcmp(type, "Content")) {
        pugi::xml_node url = node.child("url");
        std::string value = url ? url.text().as_string()
                                : node.text().as_string();
        if (pd.type == PropType::String) {
            if (value.rfind("rbxassetid://", 0) == 0 ||
                value.rfind("https://", 0) == 0) {
                ctx.Warn("Roblox cloud asset references were preserved but not downloaded. "
                         "Add authorized local files under Assets/ before offline export.");
            }
            return Variant(value);
        }
        return Variant();
    }
'@
Replace-Once $importerPath $oldStringValue $newStringValue "Roblox Content value parsing"

$oldMap = @'
        {"UIListLayout", {"UIListLayout", nullptr}},
        // Approximations:
        {"MeshPart", {"Part", "Block"}},
        {"UnionOperation", {"Part", "Block"}},
        {"Seat", {"Part", "Block"}},
'@
$newMap = @'
        {"UIListLayout", {"UIListLayout", nullptr}},
        {"Decal", {"Decal", nullptr}},
        {"Texture", {"Decal", nullptr}},
        {"MeshPart", {"MeshPart", nullptr}},
        {"UnionOperation", {"UnionOperation", nullptr}},
        // Seats still use the standard Part implementation in this runtime.
        {"Seat", {"Part", "Block"}},
'@
Replace-Once $importerPath $oldMap $newMap "Roblox Decal, Texture, MeshPart and Union mappings"

$oldMapWarning = @'
            if (cls == "MeshPart" || cls == "UnionOperation")
                ctx.Warn(cls + std::string(" imported as plain Part (mesh "
                                           "geometry unsupported)"));
'@
$newMapWarning = @'
            if (cls == "MeshPart")
                ctx.Warn("MeshPart imported as a real MeshPart instance; custom mesh geometry "
                         "still requires a locally available mesh file in project Assets/.");
            if (cls == "Texture")
                ctx.Warn("Texture objects are approximated as Decals; tiling parameters "
                         "are not fully emulated yet.");
'@
Replace-Once $importerPath $oldMapWarning $newMapWarning "Roblox class import warnings"

$oldPropMap = @'
    if (name == "Color3uint8")
        return "Color";
'@
$newPropMap = @'
    if (name == "Color3uint8")
        return "Color";
    if (name == "TextureID")
        return "TextureId";
'@
Replace-Once $importerPath $oldPropMap $newPropMap "Roblox texture property name mapping"

# Keep a sibling Assets/ folder associated with the imported Roblox place so
# any locally supplied textures and meshes are included in standalone export.

Write-Host "RBX2EXE integration patches applied."
