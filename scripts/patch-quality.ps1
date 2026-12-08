$ErrorActionPreference = "Stop"
$engine = Join-Path $PSScriptRoot "..\engine"
$editorPath = Join-Path $engine "src\editor\EditorApp.cpp"
$editorHeaderPath = Join-Path $engine "src\editor\EditorApp.h"
$settingsHeaderPath = Join-Path $engine "src\editor\Settings.h"
$settingsCppPath = Join-Path $engine "src\editor\Settings.cpp"
$guiHeaderPath = Join-Path $engine "src\core\Gui.h"
$guiCppPath = Join-Path $engine "src\core\Gui.cpp"
$guiRendererPath = Join-Path $engine "src\render\GuiRenderer.cpp"
$guiTestPath = Join-Path $engine "tests\test_gui.cpp"
$sceneRendererPath = Join-Path $engine "src\render\SceneRenderer.cpp"
$sceneRendererHeaderPath = Join-Path $engine "src\render\SceneRenderer.h"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)

function Replace-Once([string]$Path, [string]$Old, [string]$New, [string]$Description) {
    if ([string]::IsNullOrEmpty($Old)) {
        throw "Cannot apply '$Description': replacement source block is empty."
    }
    $text = [System.IO.File]::ReadAllText($Path)
    if ($text.Contains($New)) { return }
    $index = $text.IndexOf($Old, [System.StringComparison]::Ordinal)
    if ($index -lt 0) {
        throw "Cannot apply '$Description': upstream source no longer matches expected context in $Path."
    }
    $text = $text.Substring(0, $index) + $New + $text.Substring($index + $Old.Length)
    [System.IO.File]::WriteAllText($Path, $text, $utf8NoBom)
    Write-Host "Applied: $Description"
}

# ---------------------------------------------------------------------------
# Large-place performance: keep reusable buffers and cull before asset work.
# ---------------------------------------------------------------------------

Replace-Once $editorPath @'
    result.push_back(L'"');
    return result;
}
'@ @'
    result.push_back(L'"');
    return result;
}

static void ExtractEditorFrustum(const glm::mat4& vp, glm::vec4 planes[6]) {
    for (int i = 0; i < 3; ++i) {
        planes[i * 2 + 0] = glm::vec4(vp[0][3] + vp[0][i],
                                      vp[1][3] + vp[1][i],
                                      vp[2][3] + vp[2][i],
                                      vp[3][3] + vp[3][i]);
        planes[i * 2 + 1] = glm::vec4(vp[0][3] - vp[0][i],
                                      vp[1][3] - vp[1][i],
                                      vp[2][3] - vp[2][i],
                                      vp[3][3] - vp[3][i]);
    }
    for (int i = 0; i < 6; ++i)
        planes[i] /= glm::length(glm::vec3(planes[i]));
}

static bool EditorSphereVisible(const glm::vec4 planes[6],
                                const glm::vec3& center, float radius) {
    for (int i = 0; i < 6; ++i)
        if (glm::dot(glm::vec3(planes[i]), center) + planes[i].w < -radius)
            return false;
    return true;
}
'@ "editor-side frustum culling helpers"

Replace-Once $editorHeaderPath @'
    std::vector<std::weak_ptr<BasePart>> renderParts_;
'@ @'
    std::vector<std::weak_ptr<BasePart>> renderParts_;
    std::vector<RenderItem> renderItems_;
    std::vector<DecalItem> renderDecals_;
    std::vector<ParticleQuad> renderParticles_;
'@ "persistent viewport render buffers"

Replace-Once $editorPath @'
        std::vector<RenderItem> items;
        std::vector<DecalItem> decals;
        std::vector<ParticleQuad> particles;
        float frameDt = ImGui::GetIO().DeltaTime;
        items.reserve(renderParts_.size());
'@ @'
        auto& items = renderItems_;
        auto& decals = renderDecals_;
        auto& particles = renderParticles_;
        items.clear();
        decals.clear();
        particles.clear();
        float frameDt = ImGui::GetIO().DeltaTime;
        items.reserve(std::min<size_t>(renderParts_.size(), 8192));

        // Build the active camera frustum before walking the full place tree.
        // Off-screen sections do not trigger image uploads, mesh loads, decal
        // draws or render-item construction.
        float preCullAspect = float(w) / float(h);
        glm::mat4 preCullView = camera_.View();
        glm::mat4 preCullProj = camera_.Projection(preCullAspect);
        std::shared_ptr<Camera> preCullPlayCam;
        if (playSession_)
            preCullPlayCam = playSession_->CurrentCamera();
        if (preCullPlayCam) {
            const CFrame& cf = preCullPlayCam->cframe;
            preCullView = glm::lookAt(glm::vec3(cf.p),
                                      glm::vec3(cf.p + cf.LookVector()),
                                      glm::vec3(cf.UpVector()));
            preCullProj = glm::perspective(
                glm::radians(preCullPlayCam->fieldOfView),
                preCullAspect, 0.1f, 2000.0f);
        }
        glm::vec4 partFrustum[6];
        ExtractEditorFrustum(preCullProj * preCullView, partFrustum);
'@ "reuse viewport buffers and prepare camera frustum"

Replace-Once $editorPath @'
            if (d->Parent() && d->Parent()->IsA("UnionOperation"))
                continue;
            if (guiRenderer_)
                CollectDecalItems(part, *guiRenderer_, decals);
'@ @'
            if (d->Parent() && d->Parent()->IsA("UnionOperation"))
                continue;
            float boundsRadius = 0.5f * glm::length(glm::vec3(part->size));
            if (!EditorSphereVisible(partFrustum, glm::vec3(part->cframe.p),
                                     boundsRadius))
                continue;
            if (guiRenderer_)
                CollectDecalItems(part, *guiRenderer_, decals);
'@ "skip off-screen parts before per-frame asset work"

Replace-Once $sceneRendererPath @'
    for (const RenderItem& it : items) {
        // MeshParts (custom geometry), textured parts, and Water never join
'@ @'
    for (const RenderItem& it : items) {
        if (!SphereVisible(frustum, ItemCenter(it), ItemRadius(it)))
            continue;
        // MeshParts (custom geometry), textured parts, and Water never join
'@ "frustum cull opaque instanced geometry"

Replace-Once $sceneRendererHeaderPath 'static const int kShadowSize = 2048;' 'static const int kShadowSize = 1024;' "reduce shadow map resolution"
Replace-Once $sceneRendererHeaderPath 'bool ssao = true;' 'bool ssao = false;' "disable expensive SSAO by default"
Replace-Once $sceneRendererPath 'for (int i = 0; i < 10; ++i)' 'for (int i = 0; i < 4; ++i)' "reduce bloom blur passes"
Replace-Once $sceneRendererPath '// Separable gaussian ping-pong (5 iterations).' '// Separable gaussian ping-pong (2 iterations).' "update bloom quality comment"

# ---------------------------------------------------------------------------
# Roblox GUI compatibility: inset, display order, alpha, image tint, borders.
# ---------------------------------------------------------------------------

Replace-Once $guiHeaderPath @'
    bool enabled = true;
    int displayOrder = 0;
'@ @'
    bool enabled = true;
    int displayOrder = 0;
    bool ignoreGuiInset = false;
'@ "ScreenGui IgnoreGuiInset property"

Replace-Once $guiHeaderPath @'
    bool textScaled = false;
    bool clearTextOnFocus = true;
'@ @'
    bool textScaled = false;
    float textTransparency = 0.0f;
    bool clearTextOnFocus = true;
'@ "TextBox TextTransparency property"

Replace-Once $guiCppPath @'
    AddProperty<ScreenGui>(
        screenGui, "DisplayOrder", PropType::Number,
        [](ScreenGui& s) { return double(s.displayOrder); },
        [](ScreenGui& s, const Variant& v) {
            s.displayOrder = int(v.AsNumber());
        });
'@ @'
    AddProperty<ScreenGui>(
        screenGui, "DisplayOrder", PropType::Number,
        [](ScreenGui& s) { return double(s.displayOrder); },
        [](ScreenGui& s, const Variant& v) {
            s.displayOrder = int(v.AsNumber());
        });
    AddProperty<ScreenGui>(
        screenGui, "IgnoreGuiInset", PropType::Bool,
        [](ScreenGui& s) { return s.ignoreGuiInset; },
        [](ScreenGui& s, const Variant& v) { s.ignoreGuiInset = v.AsBool(); });
'@ "register ScreenGui IgnoreGuiInset"

Replace-Once $guiCppPath @'
void ResolveGuiLayout(const std::shared_ptr<ScreenGui>& screenGui,
                      const Vector2& viewportSize,
                      std::vector<ResolvedGui>& out) {
    if (!screenGui || !screenGui->enabled)
        return;
    int depth = int(out.size());
    WalkGui(screenGui, {0.0f, 0.0f}, viewportSize, depth, out);
}
'@ @'
void ResolveGuiLayout(const std::shared_ptr<ScreenGui>& screenGui,
                      const Vector2& viewportSize,
                      std::vector<ResolvedGui>& out) {
    if (!screenGui || !screenGui->enabled)
        return;
    int depth = int(out.size());
    Vector2 origin{0.0f};
    Vector2 usableSize = viewportSize;
    if (!screenGui->ignoreGuiInset) {
        constexpr float kTopBarInset = 36.0f;
        origin.y = kTopBarInset;
        usableSize.y = std::max(0.0f, usableSize.y - kTopBarInset);
    }
    WalkGui(screenGui, origin, usableSize, depth, out);
}
'@ "apply Roblox ScreenGui top-bar inset"

Replace-Once $guiCppPath @'
    ClassDescriptor* textButton = RegGui<TextButton>("TextButton", "GuiButton");
    AddTextProps<TextButton>(textButton);
'@ @'
    ClassDescriptor* textButton = RegGui<TextButton>("TextButton", "GuiButton");
    AddTextProps<TextButton>(textButton);
    AddProperty<TextButton>(
        textButton, "TextTransparency", PropType::Number,
        [](TextButton& g) { return double(g.textTransparency); },
        [](TextButton& g, const Variant& v) {
            g.textTransparency = glm::clamp(float(v.AsNumber()), 0.0f, 1.0f);
        });
'@ "register TextButton transparency"

Replace-Once $guiCppPath @'
    AddProperty<TextBox>(
        textBox, "ClearTextOnFocus", PropType::Bool,
        [](TextBox& g) { return g.clearTextOnFocus; },
        [](TextBox& g, const Variant& v) {
            g.clearTextOnFocus = v.AsBool();
        });
'@ @'
    AddProperty<TextBox>(
        textBox, "ClearTextOnFocus", PropType::Bool,
        [](TextBox& g) { return g.clearTextOnFocus; },
        [](TextBox& g, const Variant& v) {
            g.clearTextOnFocus = v.AsBool();
        });
    AddProperty<TextBox>(
        textBox, "TextTransparency", PropType::Number,
        [](TextBox& g) { return double(g.textTransparency); },
        [](TextBox& g, const Variant& v) {
            g.textTransparency = glm::clamp(float(v.AsNumber()), 0.0f, 1.0f);
        });
'@ "register TextBox transparency"

Replace-Once $guiCppPath @'
    AddProperty<ImageLabel>(
        imageLabel, "Image", PropType::String,
        [](ImageLabel& g) { return g.image; },
        [](ImageLabel& g, const Variant& v) { g.image = v.AsString(); });
'@ @'
    AddProperty<ImageLabel>(
        imageLabel, "Image", PropType::String,
        [](ImageLabel& g) { return g.image; },
        [](ImageLabel& g, const Variant& v) { g.image = v.AsString(); });
    AddProperty<ImageLabel>(
        imageLabel, "ImageColor3", PropType::Color3,
        [](ImageLabel& g) { return g.imageColor3; },
        [](ImageLabel& g, const Variant& v) { g.imageColor3 = v.AsColor3(); });
    AddProperty<ImageLabel>(
        imageLabel, "ImageTransparency", PropType::Number,
        [](ImageLabel& g) { return double(g.imageTransparency); },
        [](ImageLabel& g, const Variant& v) {
            g.imageTransparency = glm::clamp(float(v.AsNumber()), 0.0f, 1.0f);
        });
'@ "register ImageLabel tint and transparency"

Replace-Once $guiCppPath @'
    AddProperty<ImageButton>(
        imageButton, "Image", PropType::String,
        [](ImageButton& g) { return g.image; },
        [](ImageButton& g, const Variant& v) { g.image = v.AsString(); });
'@ @'
    AddProperty<ImageButton>(
        imageButton, "Image", PropType::String,
        [](ImageButton& g) { return g.image; },
        [](ImageButton& g, const Variant& v) { g.image = v.AsString(); });
    AddProperty<ImageButton>(
        imageButton, "ImageColor3", PropType::Color3,
        [](ImageButton& g) { return g.imageColor3; },
        [](ImageButton& g, const Variant& v) { g.imageColor3 = v.AsColor3(); });
    AddProperty<ImageButton>(
        imageButton, "ImageTransparency", PropType::Number,
        [](ImageButton& g) { return double(g.imageTransparency); },
        [](ImageButton& g, const Variant& v) {
            g.imageTransparency = glm::clamp(float(v.AsNumber()), 0.0f, 1.0f);
        });
'@ "register ImageButton tint and transparency"

Replace-Once $guiRendererPath @'
struct TextView {
    const std::string* text = nullptr;
    Color3 color;
    float size = 14.0f;
    bool scaled = false;
    int xAlign = 2, yAlign = 1;
};
'@ @'
struct TextView {
    const std::string* text = nullptr;
    Color3 color;
    float size = 14.0f;
    bool scaled = false;
    float alpha = 1.0f;
    int xAlign = 2, yAlign = 1;
};
'@ "add GUI text alpha field"

Replace-Once $guiRendererPath @'
    if (auto* t = dynamic_cast<TextLabel*>(g)) {
        out = {&t->text, t->textColor3, t->textSize, t->textScaled,
               t->textXAlignment.value, t->textYAlignment.value};
'@ @'
    if (auto* t = dynamic_cast<TextLabel*>(g)) {
        out = {&t->text, t->textColor3, t->textSize, t->textScaled,
               1.0f - t->textTransparency,
               t->textXAlignment.value, t->textYAlignment.value};
'@ "TextLabel transparency rendering"

Replace-Once $guiRendererPath @'
    if (auto* t = dynamic_cast<TextButton*>(g)) {
        out = {&t->text, t->textColor3, t->textSize, t->textScaled,
               t->textXAlignment.value, t->textYAlignment.value};
'@ @'
    if (auto* t = dynamic_cast<TextButton*>(g)) {
        out = {&t->text, t->textColor3, t->textSize, t->textScaled,
               1.0f - t->textTransparency,
               t->textXAlignment.value, t->textYAlignment.value};
'@ "TextButton transparency rendering"

Replace-Once $guiRendererPath @'
        out = {text, color, t->textSize, t->textScaled,
               t->textXAlignment.value, t->textYAlignment.value};
'@ @'
        out = {text, color, t->textSize, t->textScaled,
               1.0f - t->textTransparency,
               t->textXAlignment.value, t->textYAlignment.value};
'@ "TextBox transparency rendering"

Replace-Once $guiRendererPath @'
        if (g->backgroundTransparency < 1.0f)
            DrawRect(r.pos, r.size, g->backgroundColor3,
                     1.0f - g->backgroundTransparency, r.cornerRadius, fbW,
                     fbH);

        if (auto* img = dynamic_cast<ImageLabel*>(g)) {
'@ @'
        if (g->backgroundTransparency < 1.0f)
            DrawRect(r.pos, r.size, g->backgroundColor3,
                     1.0f - g->backgroundTransparency, r.cornerRadius, fbW,
                     fbH);

        if (g->borderSizePixel > 0 && r.size.x > 0.0f && r.size.y > 0.0f) {
            float b = std::min(float(g->borderSizePixel),
                               0.5f * std::min(r.size.x, r.size.y));
            if (b > 0.0f) {
                DrawRect(r.pos, {r.size.x, b}, g->borderColor3, 1.0f,
                         0.0f, fbW, fbH);
                DrawRect({r.pos.x, r.pos.y + r.size.y - b},
                         {r.size.x, b}, g->borderColor3, 1.0f,
                         0.0f, fbW, fbH);
                DrawRect(r.pos, {b, r.size.y}, g->borderColor3, 1.0f,
                         0.0f, fbW, fbH);
                DrawRect({r.pos.x + r.size.x - b, r.pos.y},
                         {b, r.size.y}, g->borderColor3, 1.0f,
                         0.0f, fbW, fbH);
            }
        }

        if (auto* img = dynamic_cast<ImageLabel*>(g)) {
'@ "render GUI object borders"

Replace-Once $guiRendererPath @'
            DrawText(*tv.text, r.pos, r.size, tv.color, 1.0f, px, tv.xAlign,
                     tv.yAlign, fbW, fbH);
'@ @'
            DrawText(*tv.text, r.pos, r.size, tv.color, tv.alpha, px, tv.xAlign,
                     tv.yAlign, fbW, fbH);
'@ "respect GUI text transparency"

# Edit-mode preview must use the same DisplayOrder behavior as PlaySession.
Replace-Once $editorPath @'
            } else if (InstancePtr sg =
                           game_->FindFirstChildOfClass("StarterGui")) {
                for (const InstancePtr& c : sg->GetChildren())
                    if (auto gui = std::dynamic_pointer_cast<ScreenGui>(c))
                        ResolveGuiLayout(gui, vpSize, resolvedGui);
            }
'@ @'
            } else if (InstancePtr sg =
                           game_->FindFirstChildOfClass("StarterGui")) {
                std::vector<std::shared_ptr<ScreenGui>> guis;
                for (const InstancePtr& c : sg->GetChildren())
                    if (auto gui = std::dynamic_pointer_cast<ScreenGui>(c))
                        guis.push_back(gui);
                std::stable_sort(guis.begin(), guis.end(),
                                 [](const auto& a, const auto& b) {
                                     return a->displayOrder < b->displayOrder;
                                 });
                for (const auto& gui : guis)
                    ResolveGuiLayout(gui, vpSize, resolvedGui);
            }
'@ "sort edit-mode ScreenGui by DisplayOrder"

# Preserve the converter's successful output so the Output panel reports
# whether cloud assets were actually downloaded.
Replace-Once $editorPath @'
    DeleteFileW(logWide.c_str());
    return true;
'@ @'
    std::ifstream logStream(std::filesystem::u8path(logPath),
                            std::ios::binary);
    std::string conversionLog(
        (std::istreambuf_iterator<char>(logStream)),
        std::istreambuf_iterator<char>());
    if (err && !conversionLog.empty())
        *err = conversionLog;
    DeleteFileW(logWide.c_str());
    return true;
'@ "retain asset collection warnings after successful conversion"

Replace-Once $editorPath @'
            AddToast("Imported " +
                     std::to_string(report.importedInstances) +
                     " instances from Roblox place");
            for (const std::string& w : report.warnings)
'@ @'
            AddToast("Imported " +
                     std::to_string(report.importedInstances) +
                     " instances from Roblox place");
            if (!err.empty())
                outputLog_.push_back({LuauHost::OutputEntry::Warn,
                                      "Roblox asset conversion:\n" + err});
            for (const std::string& w : report.warnings)
'@ "show asset conversion results in Output"

# Keep legacy GUI tests in their intended full-screen coordinate mode. The
# default-inset behavior is checked separately.
Replace-Once $guiTestPath '    auto screen = Make<ScreenGui>("ScreenGui", nullptr);' @'
    auto screen = Make<ScreenGui>("ScreenGui", nullptr);
    screen->ignoreGuiInset = true;
'@ "preserve full-screen GUI layout test coordinates"

Replace-Once $guiTestPath @'
static void TestPlayerGuiAndClicks() {
'@ @'
static void TestDefaultGuiInset() {
    auto screen = Make<ScreenGui>("ScreenGui", nullptr);
    auto frame = Make<Frame>("Frame", screen.get());
    frame->position = {{0.0f, 10}, {0.0f, 20}};
    frame->size = {{0.0f, 100}, {0.0f, 50}};
    std::vector<ResolvedGui> out;
    ResolveGuiLayout(screen, {800, 600}, out);
    CHECK(out.size() == 1);
    if (!out.empty()) {
        CHECK(out[0].pos.x == 10.0f);
        CHECK(out[0].pos.y == 56.0f);
    }
    screen->ignoreGuiInset = true;
    out.clear();
    ResolveGuiLayout(screen, {800, 600}, out);
    CHECK(out.size() == 1);
    if (!out.empty())
        CHECK(out[0].pos.y == 20.0f);
}

static void TestPlayerGuiAndClicks() {
'@ "add default ScreenGui inset test"

Replace-Once $guiTestPath @'
    auto screen = Make<ScreenGui>("ScreenGui", starterGui.get());
    auto button = Make<TextButton>("TextButton", screen.get());
'@ @'
    auto screen = Make<ScreenGui>("ScreenGui", starterGui.get());
    screen->ignoreGuiInset = true;
    auto button = Make<TextButton>("TextButton", screen.get());
'@ "keep PlaySession GUI click coordinates unchanged"

Replace-Once $guiTestPath @'
    TestLayoutMath();
    TestPlayerGuiAndClicks();
'@ @'
    TestLayoutMath();
    TestDefaultGuiInset();
    TestPlayerGuiAndClicks();
'@ "run GUI inset test"

Write-Host "RBX2EXE quality patches applied."


# ---------------------------------------------------------------------------
# Roblox account sign-in (OAuth 2.0 authorization code + PKCE).
# The helper handles the browser callback; only the public client ID is stored
# in editor settings. No Roblox password, cookie, or client secret is collected.
# ---------------------------------------------------------------------------

Replace-Once $editorHeaderPath @'
    void DrawSettings();
    void ApplySettings(); // pushes settings_ into ImGui theme/scale/language
'@ @'
    void DrawSettings();
    void StartRobloxLogin();
    void RefreshRobloxAccount();
    void ApplySettings(); // pushes settings_ into ImGui theme/scale/language
    char robloxClientIdInput_[160] = {};
    std::string robloxUsername_;
    std::string robloxDisplayName_;
    std::string robloxUserId_;
    std::string robloxAuthState_;
    std::string robloxAuthMessage_;
    double robloxAuthPollAt_ = 0.0;
'@ "Roblox sign-in editor state"

Replace-Once $editorPath '#include <fstream>' @'
#include <fstream>
#include <nlohmann/json.hpp>
#include <shellapi.h>
#pragma comment(lib, "Shell32.lib")
'@ "Roblox sign-in JSON support"

Replace-Once $editorPath @'
    settings_.Load();
    SetLanguage(settings_.language);
'@ @'
    settings_.Load();
    strncpy_s(robloxClientIdInput_, settings_.robloxClientId.c_str(),
              _TRUNCATE);
    RefreshRobloxAccount();
    SetLanguage(settings_.language);
'@ "load saved Roblox account link"

Replace-Once $editorPath @'
void EditorApp::DrawSettings() {
'@ @'
static std::string RobloxAuthFile(const char* name) {
    char localAppData[MAX_PATH] = {};
    if (!GetEnvironmentVariableA("LOCALAPPDATA", localAppData,
                                 sizeof(localAppData)))
        return {};
    return std::string(localAppData) + "\\CondeCodeStudio\\" + name;
}

void EditorApp::RefreshRobloxAccount() {
    std::ifstream accountFile(RobloxAuthFile("roblox-account.json"));
    if (accountFile) {
        auto j = nlohmann::json::parse(accountFile, nullptr, false);
        if (j.is_object()) {
            robloxUserId_ = j.value("userId", std::string{});
            robloxUsername_ = j.value("username", std::string{});
            robloxDisplayName_ = j.value("displayName", std::string{});
            if (!robloxUserId_.empty())
                robloxAuthState_ = "connected";
        }
    }

    std::ifstream statusFile(RobloxAuthFile("roblox-auth-status.json"));
    if (statusFile) {
        auto j = nlohmann::json::parse(statusFile, nullptr, false);
        if (j.is_object()) {
            const std::string state = j.value("state", std::string{});
            robloxAuthState_ = state;
            robloxAuthMessage_ = j.value("message", std::string{});
            if (state == "connected") {
                robloxUserId_ = j.value("userId", robloxUserId_);
                robloxUsername_ = j.value("username", robloxUsername_);
                robloxDisplayName_ = j.value("displayName", robloxDisplayName_);
            } else if (state == "signed_out") {
                robloxUserId_.clear();
                robloxUsername_.clear();
                robloxDisplayName_.clear();
            }
        }
    }

    // A profile JSON may have been left by an older build that did not persist
    // an OAuth session. Never treat a profile-only cache as authenticated.
    if (robloxAuthState_ == "connected" &&
        GetFileAttributesA(RobloxAuthFile("roblox-session.bin").c_str()) ==
            INVALID_FILE_ATTRIBUTES) {
        robloxAuthState_ = "signed_out";
        robloxAuthMessage_ =
            "Roblox authorization is missing or expired. Sign in again.";
    }
}

void EditorApp::StartRobloxLogin() {
    settings_.robloxClientId = robloxClientIdInput_;
    settings_.Save();
    if (settings_.robloxClientId.empty()) {
        robloxAuthState_ = "error";
        robloxAuthMessage_ = "Enter your Roblox OAuth Client ID first.";
        return;
    }

    std::vector<wchar_t> modulePath(32768, L'\0');
    DWORD length = GetModuleFileNameW(nullptr, modulePath.data(),
                                      static_cast<DWORD>(modulePath.size()));
    if (length == 0 || length >= modulePath.size()) {
        robloxAuthState_ = "error";
        robloxAuthMessage_ = "Cannot locate RBX2EXE.exe.";
        return;
    }
    std::wstring exe(modulePath.data(), length);
    size_t slash = exe.find_last_of(L"\\/");
    std::wstring directory = slash == std::wstring::npos
                                 ? L"."
                                 : exe.substr(0, slash);
    std::wstring helper = directory + L"\\RBX2EXEAuth.exe";
    if (GetFileAttributesW(helper.c_str()) == INVALID_FILE_ATTRIBUTES) {
        robloxAuthState_ = "error";
        robloxAuthMessage_ =
            "RBX2EXEAuth.exe is missing. Download the latest complete build.";
        return;
    }

    std::wstring clientId = Utf8ToWide(settings_.robloxClientId);
    std::wstring command = QuoteWindowsArgument(helper) +
                           L" --client-id " + QuoteWindowsArgument(clientId);
    std::vector<wchar_t> commandLine(command.begin(), command.end());
    commandLine.push_back(L'\0');

    STARTUPINFOW startup = {};
    startup.cb = sizeof(startup);
    PROCESS_INFORMATION process = {};
    if (!CreateProcessW(helper.c_str(), commandLine.data(), nullptr, nullptr,
                        FALSE, CREATE_NO_WINDOW, nullptr, directory.c_str(),
                        &startup, &process)) {
        robloxAuthState_ = "error";
        robloxAuthMessage_ = "Could not start the Roblox sign-in helper (Windows error " +
                             std::to_string(GetLastError()) + ").";
        return;
    }
    CloseHandle(process.hThread);
    CloseHandle(process.hProcess);
    robloxAuthState_ = "pending";
    robloxAuthMessage_ = "Complete the Roblox sign-in in your browser.";
    robloxAuthPollAt_ = 0.0;
}

void EditorApp::DrawSettings() {
'@ "Roblox OAuth browser sign-in implementation"

Replace-Once $editorPath '    ImGui::SetNextWindowSize(ImVec2(440.0f, 360.0f), ImGuiCond_FirstUseEver);' '    ImGui::SetNextWindowSize(ImVec2(480.0f, 420.0f), ImGuiCond_FirstUseEver);' "resize settings for Roblox sign-in tab"

Replace-Once $editorPath @'
    if (!ImGui::Begin(T("Settings"), &showSettings_,
                      ImGuiWindowFlags_NoDocking)) {
'@ @'
    if (ImGui::GetTime() >= robloxAuthPollAt_) {
        RefreshRobloxAccount();
        robloxAuthPollAt_ = ImGui::GetTime() + 0.5;
    }
    if (!ImGui::Begin(T("Settings"), &showSettings_,
                      ImGuiWindowFlags_NoDocking)) {
'@ "poll Roblox sign-in result"

Replace-Once $editorPath @'
        ImGui::EndTabBar();
    }

    ImGui::Spacing();
    ImGui::Separator();
'@ @'
        if (ImGui::BeginTabItem("Roblox")) {
            ImGui::Spacing();
            ImGui::TextWrapped(
                "Sign in on Roblox's official website. RBX2EXE requests profile "
                "and Asset Delivery access so it can download permitted cloud textures. "
                "It never asks for your password or browser cookies.");
            ImGui::TextDisabled(
                "The OAuth app must include openid, profile and legacy-asset:manage.");
            ImGui::Spacing();
            ImGui::TextUnformatted("Roblox OAuth Client ID");
            ImGui::SetNextItemWidth(-1.0f);
            ImGui::InputText("##robloxClientId", robloxClientIdInput_,
                             sizeof(robloxClientIdInput_));
            if (ImGui::Button("Save Client ID")) {
                settings_.robloxClientId = robloxClientIdInput_;
                settings_.Save();
                robloxAuthMessage_ = "Client ID saved.";
            }
            ImGui::SameLine();
            if (ImGui::Button("Open Roblox app credentials"))
                ShellExecuteW(nullptr, L"open",
                              L"https://create.roblox.com/dashboard/credentials",
                              nullptr, nullptr, SW_SHOWNORMAL);

            ImGui::Spacing();
            ImGui::TextDisabled("Register this exact redirect URL in your app:");
            ImGui::TextWrapped("http://localhost:47231/oauth/callback");

            ImGui::Spacing();
            ImGui::Separator();
            if (robloxAuthState_ == "connected" && !robloxUsername_.empty()) {
                ImGui::TextColored(theme::kAccent, "Connected to Roblox");
                ImGui::Text("Username: %s", robloxUsername_.c_str());
                if (!robloxDisplayName_.empty() &&
                    robloxDisplayName_ != robloxUsername_)
                    ImGui::Text("Display name: %s",
                                robloxDisplayName_.c_str());
                ImGui::TextDisabled("User ID: %s", robloxUserId_.c_str());
            } else if (robloxAuthState_ == "pending") {
                ImGui::TextUnformatted("Waiting for Roblox sign-in...");
            } else {
                ImGui::TextUnformatted("No Roblox account connected.");
            }

            if (robloxAuthState_ != "pending") {
                if (ImGui::Button("Login with Roblox"))
                    StartRobloxLogin();
            } else {
                ImGui::BeginDisabled();
                ImGui::Button("Waiting for Roblox...");
                ImGui::EndDisabled();
            }
            if (robloxAuthState_ == "connected") {
                ImGui::SameLine();
                if (ImGui::Button("Disconnect")) {
                    DeleteFileA(RobloxAuthFile("roblox-account.json").c_str());
                    DeleteFileA(RobloxAuthFile("roblox-session.bin").c_str());
                    std::ofstream signedOut(
                        RobloxAuthFile("roblox-auth-status.json"),
                        std::ios::trunc);
                    signedOut << R"({"state":"signed_out","message":"Roblox account disconnected"})";
                    robloxUsername_.clear();
                    robloxDisplayName_.clear();
                    robloxUserId_.clear();
                    robloxAuthState_ = "signed_out";
                    robloxAuthMessage_ = "Roblox account disconnected.";
                }
            }
            if (!robloxAuthMessage_.empty()) {
                ImGui::Spacing();
                ImGui::TextWrapped("%s", robloxAuthMessage_.c_str());
            }
            ImGui::EndTabItem();
        }
        ImGui::EndTabBar();
    }

    ImGui::Spacing();
    ImGui::Separator();
'@ "Roblox account settings UI"



Replace-Once $settingsHeaderPath '#include "editor/Theme.h"' @'
#include "editor/Theme.h"

#include <string>
'@ "explicit settings string include"

Replace-Once $settingsHeaderPath @'
    float autosaveMinutes = 5.0f;

    void Load(); // reads settings.json (defaults kept on any error)
'@ @'
    float autosaveMinutes = 5.0f;
    std::string robloxClientId;

    void Load(); // reads settings.json (defaults kept on any error)
'@ "persist Roblox OAuth client ID"

Replace-Once $settingsCppPath @'
    if (autosaveMinutes < 1.0f || autosaveMinutes > 60.0f)
        autosaveMinutes = 5.0f;
'@ @'
    if (autosaveMinutes < 1.0f || autosaveMinutes > 60.0f)
        autosaveMinutes = 5.0f;
    robloxClientId = j.value("robloxClientId", std::string{});
'@ "load Roblox OAuth client ID"

Replace-Once $settingsCppPath @'
    j["autosaveMinutes"] = autosaveMinutes;
    std::ofstream f(path, std::ios::trunc);
'@ @'
    j["autosaveMinutes"] = autosaveMinutes;
    j["robloxClientId"] = robloxClientId;
    std::ofstream f(path, std::ios::trunc);
'@ "save Roblox OAuth client ID"



# ---------------------------------------------------------------------------
# OAuth correction: Roblox requires client_secret at token and refresh
# exchange. Read the secret from a private stdin pipe; persist only DPAPI data.
# Also make the account window visible without navigating through Settings.
# ---------------------------------------------------------------------------

Replace-Once $editorHeaderPath @'
    void DrawSettings();
    void StartRobloxLogin();
    void RefreshRobloxAccount();
    void ApplySettings(); // pushes settings_ into ImGui theme/scale/language
    char robloxClientIdInput_[160] = {};
    std::string robloxUsername_;
'@ @'
    void DrawSettings();
    void DrawRobloxAuthDialog();
    void StartRobloxLogin();
    void RefreshRobloxAccount();
    void ApplySettings(); // pushes settings_ into ImGui theme/scale/language
    bool showRobloxAuthDialog_ = false;
    char robloxClientIdInput_[160] = {};
    char robloxClientSecretInput_[512] = {};
    std::string robloxUsername_;
'@ "visible Roblox login window state and secret input"

Replace-Once $editorPath @'
    RefreshRobloxAccount();
    SetLanguage(settings_.language);
'@ @'
    RefreshRobloxAccount();
    showRobloxAuthDialog_ = robloxAuthState_ != "connected";
    SetLanguage(settings_.language);
'@ "open Roblox login window until account is connected"

# Replace the original helper launcher with a stdin pipe. This keeps the
# Client Secret out of process command lines and settings.json.
$editorSource = [System.IO.File]::ReadAllText($editorPath)
if (-not $editorSource.Contains("Both Roblox OAuth Client ID and Client Secret are required.")) {
    $loginStart = $editorSource.IndexOf("void EditorApp::StartRobloxLogin() {",
        [System.StringComparison]::Ordinal)
    $loginEnd = $editorSource.IndexOf("void EditorApp::DrawSettings() {",
        $loginStart, [System.StringComparison]::Ordinal)
    if ($loginStart -lt 0 -or $loginEnd -lt 0) {
        throw "Cannot find Roblox sign-in function boundaries in $editorPath."
    }
    $newLogin = @'
void EditorApp::StartRobloxLogin() {
    settings_.robloxClientId = robloxClientIdInput_;
    settings_.Save();
    if (settings_.robloxClientId.empty() ||
        robloxClientSecretInput_[0] == '\0') {
        robloxAuthState_ = "error";
        robloxAuthMessage_ =
            "Both Roblox OAuth Client ID and Client Secret are required.";
        return;
    }

    std::vector<wchar_t> modulePath(32768, L'\0');
    DWORD length = GetModuleFileNameW(nullptr, modulePath.data(),
                                      static_cast<DWORD>(modulePath.size()));
    if (length == 0 || length >= modulePath.size()) {
        robloxAuthState_ = "error";
        robloxAuthMessage_ = "Cannot locate RBX2EXE.exe.";
        return;
    }
    std::wstring exe(modulePath.data(), length);
    size_t slash = exe.find_last_of(L"\\/");
    std::wstring directory = slash == std::wstring::npos
                                 ? L"."
                                 : exe.substr(0, slash);
    std::wstring helper = directory + L"\\RBX2EXEAuth.exe";
    if (GetFileAttributesW(helper.c_str()) == INVALID_FILE_ATTRIBUTES) {
        robloxAuthState_ = "error";
        robloxAuthMessage_ =
            "RBX2EXEAuth.exe is missing. Download the latest complete build.";
        return;
    }

    SECURITY_ATTRIBUTES security = {};
    security.nLength = sizeof(security);
    security.bInheritHandle = TRUE;
    HANDLE childInput = nullptr, parentInput = nullptr;
    if (!CreatePipe(&childInput, &parentInput, &security, 0) ||
        !SetHandleInformation(parentInput, HANDLE_FLAG_INHERIT, 0)) {
        DWORD code = GetLastError();
        if (childInput) CloseHandle(childInput);
        if (parentInput) CloseHandle(parentInput);
        robloxAuthState_ = "error";
        robloxAuthMessage_ = "Could not create secure sign-in input (Windows error " +
                             std::to_string(code) + ").";
        return;
    }
    HANDLE nullOutput = CreateFileW(
        L"NUL", GENERIC_WRITE, FILE_SHARE_WRITE, &security, OPEN_EXISTING,
        FILE_ATTRIBUTE_NORMAL, nullptr);
    if (nullOutput == INVALID_HANDLE_VALUE) {
        DWORD code = GetLastError();
        CloseHandle(childInput);
        CloseHandle(parentInput);
        robloxAuthState_ = "error";
        robloxAuthMessage_ = "Could not prepare sign-in helper output (Windows error " +
                             std::to_string(code) + ").";
        return;
    }

    std::wstring command = QuoteWindowsArgument(helper) + L" --login";
    std::vector<wchar_t> commandLine(command.begin(), command.end());
    commandLine.push_back(L'\0');

    STARTUPINFOW startup = {};
    startup.cb = sizeof(startup);
    startup.dwFlags = STARTF_USESTDHANDLES;
    startup.hStdInput = childInput;
    startup.hStdOutput = nullOutput;
    startup.hStdError = nullOutput;
    PROCESS_INFORMATION process = {};
    BOOL started = CreateProcessW(
        helper.c_str(), commandLine.data(), nullptr, nullptr, TRUE,
        CREATE_NO_WINDOW, nullptr, directory.c_str(), &startup, &process);
    DWORD createError = started ? ERROR_SUCCESS : GetLastError();
    CloseHandle(childInput);
    CloseHandle(nullOutput);
    if (!started) {
        CloseHandle(parentInput);
        robloxAuthState_ = "error";
        robloxAuthMessage_ = "Could not start the Roblox sign-in helper (Windows error " +
                             std::to_string(createError) + ").";
        return;
    }

    nlohmann::json credentials;
    credentials["clientId"] = settings_.robloxClientId;
    credentials["clientSecret"] = robloxClientSecretInput_;
    std::string payload = credentials.dump();
    SecureZeroMemory(robloxClientSecretInput_, sizeof(robloxClientSecretInput_));
    DWORD expected = static_cast<DWORD>(payload.size());
    DWORD written = 0;
    BOOL sent = WriteFile(parentInput, payload.data(), expected, &written, nullptr);
    SecureZeroMemory(payload.data(), payload.size());
    CloseHandle(parentInput);
    if (!sent || written != expected) {
        TerminateProcess(process.hProcess, 1);
        CloseHandle(process.hThread);
        CloseHandle(process.hProcess);
        robloxAuthState_ = "error";
        robloxAuthMessage_ =
            "Could not pass OAuth credentials to the local sign-in helper.";
        return;
    }

    CloseHandle(process.hThread);
    CloseHandle(process.hProcess);
    robloxAuthState_ = "pending";
    robloxAuthMessage_ =
        "Roblox sign-in opened in your browser. Approve access there.";
    robloxAuthPollAt_ = 0.0;
}

'@
    $editorSource = $editorSource.Substring(0, $loginStart) +
                    $newLogin + $editorSource.Substring($loginEnd)
    [System.IO.File]::WriteAllText($editorPath, $editorSource, $utf8NoBom)
}

Replace-Once $editorPath @'
            ImGui::InputText("##robloxClientId", robloxClientIdInput_,
                             sizeof(robloxClientIdInput_));
            if (ImGui::Button("Save Client ID")) {
'@ @'
            ImGui::InputText("##robloxClientId", robloxClientIdInput_,
                             sizeof(robloxClientIdInput_));
            ImGui::TextUnformatted("Roblox OAuth Client Secret");
            ImGui::SetNextItemWidth(-1.0f);
            ImGui::InputText("##robloxClientSecret", robloxClientSecretInput_,
                             sizeof(robloxClientSecretInput_),
                             ImGuiInputTextFlags_Password);
            if (ImGui::Button("Save Client ID")) {
'@ "add Client Secret field to Settings"

Replace-Once $editorPath @'
        if (ImGui::MenuItem(T("Settings..."), nullptr, false))
            showSettings_ = true;
        ImGui::Separator();
'@ @'
        if (ImGui::MenuItem(T("Settings..."), nullptr, false))
            showSettings_ = true;
        if (ImGui::MenuItem("Roblox Account..."))
            showRobloxAuthDialog_ = true;
        ImGui::Separator();
'@ "add Roblox Account menu item"

Replace-Once $editorPath @'
    DrawSettings();
    DrawWelcome();
    DrawToasts();
'@ @'
    DrawSettings();
    DrawWelcome();
    DrawRobloxAuthDialog();
    DrawToasts();
'@ "draw Roblox account window every frame"

Replace-Once $editorPath @'
        if (renderer_)
            ImGui::MenuItem("Ambient Occlusion", nullptr, &renderer_->ssao);
        ImGui::SetNextItemWidth(160.0f);
'@ @'
        if (renderer_) {
            ImGui::MenuItem("Ambient Occlusion", nullptr, &renderer_->ssao);
            ImGui::MenuItem("Dynamic Shadows", nullptr, &renderer_->shadows);
            ImGui::MenuItem("Bloom", nullptr, &renderer_->bloomEnabled);
        }
        ImGui::SetNextItemWidth(160.0f);
'@ "add low graphics controls to View menu"

Replace-Once $editorPath @'
void EditorApp::DrawSettings() {
'@ @'
static void DisconnectRobloxAccountFiles() {
    DeleteFileA(RobloxAuthFile("roblox-account.json").c_str());
    DeleteFileA(RobloxAuthFile("roblox-session.bin").c_str());
    std::ofstream signedOut(RobloxAuthFile("roblox-auth-status.json"),
                            std::ios::trunc);
    signedOut << R"({"state":"signed_out","message":"Roblox account disconnected"})";
}

void EditorApp::DrawRobloxAuthDialog() {
    if (!showRobloxAuthDialog_ || smokeFrame_ >= 0)
        return;
    if (ImGui::GetTime() >= robloxAuthPollAt_) {
        RefreshRobloxAccount();
        robloxAuthPollAt_ = ImGui::GetTime() + 0.5;
    }

    const ImGuiViewport* vp = ImGui::GetMainViewport();
    ImGui::SetNextWindowPos(
        ImVec2(vp->WorkPos.x + vp->WorkSize.x - 18.0f,
               vp->WorkPos.y + 44.0f),
        ImGuiCond_Appearing, ImVec2(1.0f, 0.0f));
    ImGui::SetNextWindowSize(ImVec2(470.0f, 0.0f), ImGuiCond_FirstUseEver);
    if (!ImGui::Begin("Roblox Account", &showRobloxAuthDialog_,
                      ImGuiWindowFlags_NoDocking |
                          ImGuiWindowFlags_NoCollapse)) {
        ImGui::End();
        return;
    }

    if (robloxAuthState_ == "connected" && !robloxUsername_.empty()) {
        ImGui::TextColored(theme::kAccent, "Roblox account connected");
        ImGui::Text("Username: %s", robloxUsername_.c_str());
        if (!robloxDisplayName_.empty() &&
            robloxDisplayName_ != robloxUsername_)
            ImGui::Text("Display name: %s", robloxDisplayName_.c_str());
        ImGui::TextDisabled("User ID: %s", robloxUserId_.c_str());
        if (ImGui::Button("Disconnect Roblox")) {
            DisconnectRobloxAccountFiles();
            robloxUsername_.clear();
            robloxDisplayName_.clear();
            robloxUserId_.clear();
            robloxAuthState_ = "signed_out";
            robloxAuthMessage_ = "Roblox account disconnected.";
        }
    } else {
        ImGui::TextWrapped(
            "Connect Roblox to download cloud textures when importing "
            ".rbxl and .rbxlx places.");
        ImGui::Spacing();
        if (ImGui::Button("Open Roblox OAuth App Dashboard"))
            ShellExecuteW(nullptr, L"open",
                          L"https://create.roblox.com/dashboard/credentials",
                          nullptr, nullptr, SW_SHOWNORMAL);
        ImGui::TextWrapped(
            "Create an OAuth app in Roblox Creator Dashboard. Add these "
            "scopes: openid, profile, legacy-asset:manage.");
        ImGui::TextDisabled("Redirect URL:");
        ImGui::TextWrapped("http://localhost:47231/oauth/callback");
        ImGui::Separator();
        ImGui::TextUnformatted("Client ID");
        ImGui::SetNextItemWidth(-1.0f);
        ImGui::InputText("##robloxLoginClientId", robloxClientIdInput_,
                         sizeof(robloxClientIdInput_));
        ImGui::TextUnformatted("Client Secret");
        ImGui::SetNextItemWidth(-1.0f);
        ImGui::InputText("##robloxLoginClientSecret", robloxClientSecretInput_,
                         sizeof(robloxClientSecretInput_),
                         ImGuiInputTextFlags_Password);
        ImGui::Spacing();
        if (robloxAuthState_ == "pending") {
            ImGui::BeginDisabled();
            ImGui::Button("Waiting for Roblox approval...");
            ImGui::EndDisabled();
        } else if (ImGui::Button("Continue with Roblox")) {
            StartRobloxLogin();
        }
    }

    if (!robloxAuthMessage_.empty()) {
        ImGui::Spacing();
        ImGui::Separator();
        ImGui::TextWrapped("%s", robloxAuthMessage_.c_str());
    }
    ImGui::End();
}

void EditorApp::DrawSettings() {
'@ "add visible Roblox account window"



# ---------------------------------------------------------------------------
# GPU low-load defaults for large imported places.
# Shadows and bloom remain user-toggleable in View, but are off by default.
# ---------------------------------------------------------------------------

Replace-Once $sceneRendererHeaderPath 'inline constexpr int kMaxLights = 16;' 'inline constexpr int kMaxLights = 8;' "cap expensive per-pixel dynamic lights"
Replace-Once $sceneRendererHeaderPath 'bool ssao = false;' @'
bool ssao = false;
    bool shadows = false;
    bool bloomEnabled = false;
'@ "low-load render defaults"

Replace-Once $sceneRendererPath '#define MAX_LIGHTS 16' '#define MAX_LIGHTS 8' "match shader light limit"
Replace-Once $sceneRendererPath 'uniform sampler2D uShadowMap;' @'
uniform sampler2D uShadowMap;
uniform int uShadowsEnabled;
'@ "add shadow shader toggle"
Replace-Once $sceneRendererPath @'
float shadowFactor(vec3 n) {
    vec3 proj = vLightSpace.xyz / vLightSpace.w;
'@ @'
float shadowFactor(vec3 n) {
    if (uShadowsEnabled == 0) return 1.0;
    vec3 proj = vLightSpace.xyz / vLightSpace.w;
'@ "skip shadow sampling when shadows are disabled"
Replace-Once $sceneRendererPath @'
    // 5x5 PCF (M53): softer, less aliased contact edges than the 3x3 kernel.
    vec2 texel = 1.0 / vec2(textureSize(uShadowMap, 0));
    for (int x = -2; x <= 2; ++x)
        for (int y = -2; y <= 2; ++y) {
            float d = texture(uShadowMap, proj.xy + vec2(x, y) * texel).r;
            lit += proj.z - bias > d ? 0.0 : 1.0;
        }
    return lit / 25.0;
'@ @'
    // 3x3 PCF: lower bandwidth than the old 5x5 kernel.
    vec2 texel = 1.0 / vec2(textureSize(uShadowMap, 0));
    for (int x = -1; x <= 1; ++x)
        for (int y = -1; y <= 1; ++y) {
            float d = texture(uShadowMap, proj.xy + vec2(x, y) * texel).r;
            lit += proj.z - bias > d ? 0.0 : 1.0;
        }
    return lit / 9.0;
'@ "reduce shadow PCF taps from 25 to 9"

Replace-Once $sceneRendererPath '    RenderShadowPass(lightVP, items);' @'
    if (shadows) {
        RenderShadowPass(lightVP, items);
    } else {
        // Keep the depth map fully lit while avoiding a full-scene shadow pass.
        glBindFramebuffer(GL_FRAMEBUFFER, shadowFbo_);
        glViewport(0, 0, kShadowSize, kShadowSize);
        glClearDepth(1.0);
        glClear(GL_DEPTH_BUFFER_BIT);
        glBindFramebuffer(GL_FRAMEBUFFER, 0);
    }
'@ "skip full-scene shadow rendering in low-load mode"

Replace-Once $sceneRendererPath '    litShader_.SetInt("uShadowMap", 1);' @'
    litShader_.SetInt("uShadowMap", 1);
    litShader_.SetInt("uShadowsEnabled", shadows ? 1 : 0);
'@ "set shadow toggle for individual shader"
Replace-Once $sceneRendererPath '    litInstShader_.SetInt("uShadowMap", 1);' @'
    litInstShader_.SetInt("uShadowMap", 1);
    litInstShader_.SetInt("uShadowsEnabled", shadows ? 1 : 0);
'@ "set shadow toggle for instanced shader"

Replace-Once $sceneRendererPath @'
    // Bright pass: HDR scene -> bloom[0] (half res).
    bloomFbo_[0].Bind();
    glClear(GL_COLOR_BUFFER_BIT);
    brightShader_.Use();
    brightShader_.SetInt("uScene", 0);
    glBindTexture(GL_TEXTURE_2D, fbo_.ColorTexture());
    glDrawArrays(GL_TRIANGLES, 0, 3);

    // Separable gaussian ping-pong (2 iterations).
    blurShader_.Use();
    blurShader_.SetInt("uTex", 0);
    bool src = 0;
    for (int i = 0; i < 4; ++i) {
        Framebuffer& dst = bloomFbo_[!src];
        dst.Bind();
        glClear(GL_COLOR_BUFFER_BIT);
        if (i % 2 == 0)
            blurShader_.SetVec2("uDir", {1.0f / float(bw), 0.0f});
        else
            blurShader_.SetVec2("uDir", {0.0f, 1.0f / float(bh)});
        glBindTexture(GL_TEXTURE_2D, bloomFbo_[src].ColorTexture());
        glDrawArrays(GL_TRIANGLES, 0, 3);
        src = !src;
    }
'@ @'
    bool src = 0;
    if (bloomEnabled) {
        // Bright pass: HDR scene -> bloom[0] (half res).
        bloomFbo_[0].Bind();
        glClear(GL_COLOR_BUFFER_BIT);
        brightShader_.Use();
        brightShader_.SetInt("uScene", 0);
        glBindTexture(GL_TEXTURE_2D, fbo_.ColorTexture());
        glDrawArrays(GL_TRIANGLES, 0, 3);

        // Separable gaussian ping-pong (2 iterations).
        blurShader_.Use();
        blurShader_.SetInt("uTex", 0);
        for (int i = 0; i < 4; ++i) {
            Framebuffer& dst = bloomFbo_[!src];
            dst.Bind();
            glClear(GL_COLOR_BUFFER_BIT);
            if (i % 2 == 0)
                blurShader_.SetVec2("uDir", {1.0f / float(bw), 0.0f});
            else
                blurShader_.SetVec2("uDir", {0.0f, 1.0f / float(bh)});
            glBindTexture(GL_TEXTURE_2D, bloomFbo_[src].ColorTexture());
            glDrawArrays(GL_TRIANGLES, 0, 3);
            src = !src;
        }
    } else {
        // A black bloom texture keeps the composite shader path unchanged.
        bloomFbo_[0].Bind();
        glClearColor(0.0f, 0.0f, 0.0f, 0.0f);
        glClear(GL_COLOR_BUFFER_BIT);
    }
'@ "skip bright pass and blur when bloom is disabled"

Replace-Once $sceneRendererPath '    compositeShader_.SetFloat("uBloomStrength", bloom);' '    compositeShader_.SetFloat("uBloomStrength", bloomEnabled ? bloom : 0.0f);' "disable bloom contribution in low-load mode"

# Keep the upstream FBM material shader unchanged; GPU savings come from
# disabled shadows/bloom and the reduced light/PCF work above.


Replace-Once $editorPath @'
    robloxAuthState_ = "pending";
    robloxAuthMessage_ =
        "Roblox sign-in opened in your browser. Approve access there.";
'@ @'
    {
        std::ofstream pendingStatus(
            RobloxAuthFile("roblox-auth-status.json"), std::ios::trunc);
        pendingStatus << R"({"state":"pending","message":"Waiting for Roblox authorization in your browser."})";
    }
    robloxAuthState_ = "pending";
    robloxAuthMessage_ =
        "Roblox sign-in opened in your browser. Approve access there.";
'@ "write pending OAuth state before helper starts"
