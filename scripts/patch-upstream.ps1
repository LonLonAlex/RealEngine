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
    if ([string]::IsNullOrEmpty($Old)) {
        throw "Cannot apply '$Description': replacement source block is empty."
    }
    Write-Host "Applying '$Description'..."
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
static bool ConvertRobloxPlace(const std::string& sourcePath,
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
        if (err) *err = "cannot create a temporary import folder";
        return false;
    }

    char tempName[MAX_PATH] = {};
    if (GetTempFileNameA(tempDir, "rbx", 0, tempName) == 0) {
        if (err) *err = "cannot reserve a temporary import folder";
        return false;
    }
    DeleteFileA(tempName);
    if (!CreateDirectoryA(tempName, nullptr)) {
        if (err) *err = "cannot create temporary import folder (Windows error " +
                        std::to_string(GetLastError()) + ")";
        return false;
    }

    std::string importRoot(tempName);
    convertedPath = importRoot + "\\place.rbxlx";
    std::string assetsDir = importRoot + "\\Assets";
    std::string logPath = importRoot + "\\converter.log";

    SECURITY_ATTRIBUTES security = {};
    security.nLength = sizeof(security);
    security.bInheritHandle = TRUE;
    HANDLE logFile = CreateFileA(
        logPath.c_str(), GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE,
        &security, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (logFile == INVALID_HANDLE_VALUE) {
        if (err) *err = "cannot create converter log (Windows error " +
                        std::to_string(GetLastError()) + ")";
        return false;
    }
    HANDLE nullInput = CreateFileA(
        "NUL", GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE,
        &security, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (nullInput == INVALID_HANDLE_VALUE) {
        CloseHandle(logFile);
        if (err) *err = "cannot open NUL input for converter";
        return false;
    }

    std::string command = "\"" + converterPath + "\" \"" + sourcePath +
                          "\" \"" + convertedPath + "\" \"" + assetsDir + "\"";
    std::vector<char> commandLine(command.begin(), command.end());
    commandLine.push_back('\0');

    STARTUPINFOA startup = {};
    startup.cb = sizeof(startup);
    startup.dwFlags = STARTF_USESTDHANDLES;
    startup.hStdInput = nullInput;
    startup.hStdOutput = logFile;
    startup.hStdError = logFile;
    PROCESS_INFORMATION process = {};
    BOOL started = CreateProcessA(
        converterPath.c_str(), commandLine.data(), nullptr, nullptr, TRUE,
        CREATE_NO_WINDOW, nullptr, exeDir.c_str(), &startup, &process);
    CloseHandle(nullInput);
    CloseHandle(logFile);
    if (!started) {
        if (err) *err = "cannot start RBX2RBXLX.exe (Windows error " +
                        std::to_string(GetLastError()) + ")";
        return false;
    }

    WaitForSingleObject(process.hProcess, INFINITE);
    DWORD exitCode = 1;
    GetExitCodeProcess(process.hProcess, &exitCode);
    CloseHandle(process.hThread);
    CloseHandle(process.hProcess);

    if (exitCode != 0 ||
        !std::ifstream(convertedPath, std::ios::binary).good()) {
        std::ifstream logFileIn(logPath, std::ios::binary);
        std::string converterOutput(
            (std::istreambuf_iterator<char>(logFileIn)),
            std::istreambuf_iterator<char>());
        if (converterOutput.size() > 16000) {
            converterOutput = converterOutput.substr(0, 16000) +
                              "\n...[log truncated; see " + logPath + "]";
        }
        if (converterOutput.empty())
            converterOutput = "(converter produced no diagnostic output)";
        if (err) {
            *err = "Roblox place conversion failed (exit code " +
                   std::to_string(exitCode) + "). Converter output:\n" +
                   converterOutput + "\nFull log: " + logPath;
        }
        return false;
    }

    DeleteFileA(logPath.c_str());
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
    if ((isRbxl || isRbxlx) && !ConvertRobloxPlace(path, importPath, &err)) {
        outputLog_.push_back({LuauHost::OutputEntry::Error, err});
        AddToast("RBXL conversion failed — see Output", 2);
        return;
    }

    if (isRbxlx || isRbxl) {
        RbxlxReport report;
        auto imported = ImportRbxlxFile(importPath, report, &err);
        if (imported) {
            ClearSelection();
            undo_.Clear();
            ResetEditHost();
            debugPhysics_ = false;
            debugPhysicsBinding_.Clear();
            game_ = imported;
            placePath_.clear(); // force Save As to the native format
            DetectProject(importPath);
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



# Prefer a place-provided StarterPlayer.StarterCharacter. This preserves the
# saved creator rig, parts, accessories and part colours where the importer
# supports those objects. The controller drives all imported BaseParts from
# their saved offsets relative to HumanoidRootPart.
$oldSpawnSetup = @'
    auto model = ClassRegistry::Get().Create("Model");
    model->name = "Player1";
    limbs_.clear();
'@
$newSpawnSetup = @'
    limbs_.clear();
    head_.reset();

    InstancePtr starterPlayer = game_->GetService("StarterPlayer");
    InstancePtr starterTemplate =
        starterPlayer ? starterPlayer->FindFirstChild("StarterCharacter") : nullptr;
    if (starterTemplate && starterTemplate->IsA("Model")) {
        InstancePtr saved = starterTemplate->Clone();
        saved->name = "Player1";
        auto savedRoot = std::dynamic_pointer_cast<BasePart>(
            saved->FindFirstChild("HumanoidRootPart"));
        auto savedHumanoid = std::dynamic_pointer_cast<Humanoid>(
            saved->FindFirstChildOfClass("Humanoid"));

        if (savedRoot) {
            CFrame sourceRoot = savedRoot->cframe;
            glm::mat3 inverseRoot = glm::transpose(sourceRoot.R);

            for (const InstancePtr& desc : saved->GetDescendants()) {
                if (!desc->IsA("BasePart") || desc.get() == savedRoot.get())
                    continue;

                auto part = std::static_pointer_cast<BasePart>(desc);
                part->anchored = true;
                part->canCollide = false;

                Limb limb;
                limb.part = part;
                limb.offset = inverseRoot * (part->cframe.p - sourceRoot.p);
                limb.baseRot = inverseRoot * part->cframe.R;
                limb.bobs = false;

                if (part->name == "Torso")
                    limb.chain = {{Vector3{0, 0, 0}, kSpine}};
                else if (part->name == "Head") {
                    head_ = part;
                    limb.chain = {{Vector3{0, 0, 0}, kSpine},
                                  {Vector3{0, 1, 0}, kHead}};
                } else if (part->name == "Left Arm")
                    limb.chain = {{Vector3{-1, 1, 0}, kShoulderL}};
                else if (part->name == "Right Arm")
                    limb.chain = {{Vector3{1, 1, 0}, kShoulderR}};
                else if (part->name == "Left Leg")
                    limb.chain = {{Vector3{-0.5f, -1, 0}, kHipL}};
                else if (part->name == "Right Leg")
                    limb.chain = {{Vector3{0.5f, -1, 0}, kHipR}};

                limbs_.push_back(std::move(limb));
            }

            savedRoot->cframe = spawnCF;
            savedRoot->anchored = true;
            savedRoot->canCollide = false;
            savedRoot->transparency = 1.0f;
            root_ = savedRoot;

            if (!savedHumanoid) {
                savedHumanoid = std::static_pointer_cast<Humanoid>(
                    ClassRegistry::Get().Create("Humanoid"));
                savedHumanoid->SetParent(saved.get());
            }
            savedHumanoid->health = savedHumanoid->maxHealth;
            humanoid_ = savedHumanoid;
            if (!savedHumanoid->FindFirstChildOfClass("Animator"))
                ClassRegistry::Get().Create("Animator")->SetParent(savedHumanoid.get());

            saved->SetParent(ws.get());
            character_ = saved;
            lastPos_ = spawnCF.p;
            measuredVel_ = Vector3(0.0f);

            if (auto player = player_.lock()) {
                player->character = saved;
                player->characterAdded.Fire({Variant(saved)});
            }
            if (firstPerson_)
                SetCharacterVisible(false);
            AnimateLimbs(0.0f, 0.0f);
            return;
        }
    }

    auto model = ClassRegistry::Get().Create("Model");
    model->name = "Player1";
'@
Replace-Once $characterPath $oldSpawnSetup $newSpawnSetup "StarterCharacter support"

# Standard classic Roblox R6 fallback when the place has no StarterCharacter.
$newR6Avatar = @'
    // RBX2EXE fallback: classic six-part Roblox R6 proportions and plastic.
    // Saved StarterCharacter models take precedence in the block above.
    BrickColor skin = BrickColor::FromName("Bright yellow");
    BrickColor shirt = BrickColor::FromName("Bright blue");
    BrickColor pants = BrickColor::FromName("Bright green");

    auto root = MakeBodyPart("HumanoidRootPart", {2.0f, 2.0f, 1.0f},
                             BrickColor::FromName("Medium stone grey"),
                             model.get(), "Block", "Plastic");
    root->transparency = 1.0f;
    root->canCollide = false;
    root->cframe = spawnCF;
    root_ = root;

    auto addR6 = [&](const std::shared_ptr<BasePart>& part,
                     const Vector3& offset,
                     const std::vector<RigJoint>& chain) {
        Limb limb;
        limb.part = part;
        limb.offset = offset;
        limb.chain = chain;
        limb.baseRot = glm::mat3(1.0f);
        limb.bobs = false;
        limbs_.push_back(std::move(limb));
    };

    auto torso = MakeBodyPart("Torso", {2.0f, 2.0f, 1.0f}, shirt,
                              model.get(), "Block", "Plastic");
    addR6(torso, {0.0f, 0.0f, 0.0f},
          {{Vector3{0.0f, 0.0f, 0.0f}, kSpine}});

    auto head = MakeBodyPart("Head", {2.0f, 1.0f, 1.0f}, skin,
                             model.get(), "Block", "Plastic");
    head_ = head;
    addR6(head, {0.0f, 1.5f, 0.0f},
          {{Vector3{0.0f, 0.0f, 0.0f}, kSpine},
           {Vector3{0.0f, 1.0f, 0.0f}, kHead}});

    auto leftArm = MakeBodyPart("Left Arm", {1.0f, 2.0f, 1.0f}, skin,
                                model.get(), "Block", "Plastic");
    addR6(leftArm, {-1.5f, 0.0f, 0.0f},
          {{Vector3{-1.0f, 1.0f, 0.0f}, kShoulderL}});

    auto rightArm = MakeBodyPart("Right Arm", {1.0f, 2.0f, 1.0f}, skin,
                                 model.get(), "Block", "Plastic");
    addR6(rightArm, {1.5f, 0.0f, 0.0f},
          {{Vector3{1.0f, 1.0f, 0.0f}, kShoulderR}});

    auto leftLeg = MakeBodyPart("Left Leg", {1.0f, 2.0f, 1.0f}, pants,
                                model.get(), "Block", "Plastic");
    addR6(leftLeg, {-0.5f, -2.0f, 0.0f},
          {{Vector3{-0.5f, -1.0f, 0.0f}, kHipL}});

    auto rightLeg = MakeBodyPart("Right Leg", {1.0f, 2.0f, 1.0f}, pants,
                                 model.get(), "Block", "Plastic");
    addR6(rightLeg, {0.5f, -2.0f, 0.0f},
          {{Vector3{0.5f, -1.0f, 0.0f}, kHipR}});

'@
Replace-Range $characterPath "    // M63 avatar: an anatomically-proportioned mannequin" "    auto humanoid = std::static_pointer_cast<Humanoid>(" $newR6Avatar "// RBX2EXE fallback: classic six-part Roblox R6 proportions" "classic R6 fallback avatar"

Write-Host "RBX2EXE integration patches applied."
