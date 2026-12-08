# RealEngine

RealEngine — самостоятельный 3D-редактор и runtime для Windows. Цель проекта — переносить часть содержимого Roblox place в собственную игру RealEngine и собирать её в отдельный `.exe`. Это не Roblox Player и не полная копия Roblox Engine.

## RealEngine 0.8.2

В репозитории есть три Windows-приложения:

| Файл | Назначение |
|---|---|
| `RealEngine.exe` | Редактор сцены |
| `realengine-compiler.exe` | Конвертация Roblox place/model в пакет игры |
| `realengine-runtime.exe` | Игровой runtime, который компилятор встраивает в итоговый EXE |
| `BuildGame.bat` + `BuildGame.ps1` | Мастер выбора исходного файла, ключа Roblox и выходного EXE |

## Сборка отдельной игры Game.exe

1. Открой GitHub → Actions → **Build RealEngine** → **Run workflow**.
2. Скачай артефакт `RealEngine-windows-x64` и распакуй **все файлы в одну папку**.
3. Запусти `BuildGame.bat`.
4. Выбери Roblox place/model: `.rbxl`, `.rbxlx`, `.rbxm` или `.rbxmx`.
5. При желании введи Roblox username — компилятор попробует встроить 3D-аватар с аксессуарами.
6. Для текстур и аватара введи Roblox Open Cloud API key в скрытое поле. Для ассетов нужен `legacy-asset:manage`, а для 3D-аватара также `thumbnail:read` (Thumbnails → Read). Ключ не записывается в проект и не встраивается в итоговый EXE.
7. Выбери имя/путь итогового `Game.exe` и дождись завершения сборки.

Можно использовать и бинарный `.rbxl` — конвертация в огромный XML-файл `.rbxlx` не требуется.

### Ключ для текстур Roblox

Roblox ограничил неавторизованное скачивание многих ассетов. Старые адреса Asset Delivery часто возвращают 401, а повторение запросов приводит к 429. Поэтому компилятор использует Open Cloud Asset Delivery API:

`https://apis.roblox.com/asset-delivery-api/v1/assetId/{assetId}`

Создай API key в [Roblox Creator Hub](https://create.roblox.com/dashboard/credentials), включи scope **legacy-asset:manage** и добавь доступ к тем ассетам, которые нужно скачать. Для получения 3D-аватара этим же ключом дополнительно включи **`thumbnail:read` (Thumbnails → Read)**. Ключ вводится в PowerShell как скрытый ввод; он передаётся компилятору через временную переменную окружения и удаляется после сборки. Официальное описание endpoint и требований: [Roblox Assets API](https://create.roblox.com/docs/cloud/reference/features/assets) и [Assets usage guide](https://create.roblox.com/docs/cloud/guides/usage-assets).

Компилятор скачивает ассеты по одному, уважает `Retry-After`, делает повторные попытки после HTTP 429 и прекращает пакет запросов при общей ошибке авторизации/лимита, чтобы не долбить Roblox десятками бесполезных запросов. Успешные изображения кэшируются в `%LOCALAPPDATA%\\RealEngine\\CompilerTextureCache` и встраиваются в `Game.exe`. Если API key пустой или не имеет доступа к ассету, игра всё равно собирается, но недоступная текстура не появится.

## Что переносит компилятор сейчас

### 3D-сцена и текстуры

- Читает `.rbxl`, `.rbxlx`, `.rbxm`, `.rbxmx`.
- Конвертирует обычные `Part` в блоки, сферы и цилиндры; переносит Position/CFrame, Size, Color, Transparency и Anchored.
- Читает `SpawnLocation` и использует её как точку появления.
- Переносит `TextureID` и `SurfaceAppearance.ColorMap`; также читает `RoughnessMap`, `MetalnessMap` и `NormalMap`.
- Для обычных `Part` применяет ColorMap и объединяет RoughnessMap/MetalnessMap в PBR-карту Bevy.
- Дочерние `Decal` и `Texture` размещаются на нужной грани, с масштабом по фактическому размеру детали; для `Texture` используются `StudsPerTileU/V`, tint и Transparency.
- Загружает публичные/доступные изображения с API key, кэширует их и встраивает в конечную игру.
- Изображения GUI (`ImageLabel`, `ImageButton`) также входят в список ресурсов.

**Ограничение геометрии:** `MeshPart`, `UnionOperation`, `WedgePart`, `CornerWedgePart`, `TrussPart`, `Seat` пока заменяются блоками-прокси. Поэтому их исходная форма и UV-развёртка не совпадут с Roblox, даже если исходная текстура успешно скачана. NormalMap считывается и встраивается, но пока не применяется: runtime ещё не генерирует tangent-векторы для мешей. Точный перенос mesh-геометрии/UV, NormalMap и части визуальных свойств остаётся отдельной задачей.

### GUI

Компилятор больше не складывает все элементы интерфейса в одну панель. Он сохраняет и runtime отображает:

- Иерархию `ScreenGui` и вложенных GuiObject.
- `Position`, `Size` (UDim2), `AnchorPoint`.
- `Visible`, `Enabled`, `DisplayOrder`, `ZIndex`.
- Фон, прозрачность, рамку, текст, цвет текста, размер текста, выравнивание, TextWrapped и TextScaled.
- Изображения ImageLabel/ImageButton, если ассет доступен для скачивания.
- Нажатия TextButton/ImageButton и ввод в TextBox в базовом runtime UI.

При старте игры открывается окно выбора отображаемого ника. Если аватар был встроен при компиляции, поле по умолчанию заполняется его Roblox username. Это поле меняет имя над игроком, но не переключает аватар на другой Roblox-аккаунт. После запуска клавиша **F1** открывает настройки runtime: изменение ника, дистанция камеры и Luau output. Колесо мыши тоже меняет zoom, ПКМ + мышь вращает камеру. UIListLayout (вертикальный/горизонтальный список), UIPadding, UICorner и UIStroke переводятся в соответствующие runtime-настройки.

**Пока не воспроизводятся один-в-один:** UIGridLayout, UIGradient, UIScale, ScrollingFrame scrolling, VideoFrame, ViewportFrame, точные Roblox-шрифты и RichText, сложные ScreenGui safe-area правила, адаптивное поведение каждого UI класса и сложные анимации интерфейса. GUI Rotation пока не отображается. UIListLayout поддерживает обычное вертикальное/горизонтальное расположение, но не все варианты Roblox sorting/wrapping. В таких случаях компилятор выводит предупреждения, а не утверждает, что интерфейс полностью совместим.

### Luau

Исходники `Script` и `LocalScript` включаются в пакет и запускаются Luau runtime (ModuleScript сохраняются, но автоматически не запускаются). Доступны базовые функции:

```lua
print("Game started")
warn("Example warning")

-- Create a simple part in the compiled game:
spawn_part("BridgeBlock", 0, 5, 10)

-- Same helper is available through workspace:
workspace.spawn_part("Platform", 4, 2, 0)

-- Connect a button by its exact Roblox instance Name:
on_button_click("StartButton", [[
    print("Start button pressed")
]])
```

Это настоящий Luau runtime, но пока не полный Roblox API. `on_button_click` связывает обработчик Luau-кодом по имени TextButton/ImageButton; обработчик сейчас запускается в отдельном краткоживущем Luau-контексте и поддерживает `print`. `game:GetService`, `Players`, `RunService`, `RemoteEvent`, `DataStore`, `TweenService`, `Instance.new`, Roblox-сетевая репликация, `task.wait` и все игровые классы/события ещё не эмулируются. Скрипты, которые используют эти API, нужно адаптировать. Ошибки исполнения показываются в **F1 → Luau output**.

### Управление Game.exe

- WASD — движение.
- Shift — бег.
- Space — прыжок.
- ПКМ + мышь — поворот камеры.
- Колесо мыши — zoom.
- F1 — настройки, ник игрока, zoom и Luau output.

Если при сборке был задан username и API key с `thumbnail:read` (Thumbnails → Read), runtime использует встроенный Roblox Avatar 3D OBJ с доступными текстурами и аксессуарами; иначе появляется базовый R6-прототип. Стартовое окно позволяет выбрать отображаемое имя (по умолчанию используется username встроенного аватара). Avatar 3D отдаёт статическую геометрию, а не скелет с AnimationController, поэтому оригинальные Roblox-анимации не переносятся — для аватара применяется лёгкое процедурное движение.

## Редактор RealEngine Studio

Редактор сохраняет/открывает `.realproj`, позволяет создавать блоки, сферы, цилиндры и простой Player-риг, выбирать объекты в viewport, редактировать Transform/цвет/Anchored и работать с Luau-песочницей. Это отдельная программа от собранной игры.

## Плагин Roblox Studio

Исходник локального плагина: `studio-plugin/RealEngineExporter.lua`.

Плагин добавляет кнопку RealEngine и сохраняет выбранные корневые объекты основных сервисов Roblox в `RealEngine_Export.rbxm`. Этот файл можно выбрать в `BuildGame.bat` или открыть в редакторе. Для полного места предпочтительно сохранить целый place из Studio в `.rbxl`.

Установка: создай временный Script в ServerStorage, вставь код плагина, выбери **Plugins → Save as Local Plugin**, затем удали временный Script. Плагин сам не собирает EXE — сборку выполняет `realengine-compiler.exe`.

## Сборка из исходников

Нужен установленный Rust stable:

```powershell
cargo build --release --bins
```

## GitHub Actions

Workflow запускается **только вручную**. Push в `main` не запускает сборку.

Успешная Windows x64 сборка публикует артефакт `RealEngine-windows-x64` со следующими файлами:

- `RealEngine.exe`
- `realengine-compiler.exe`
- `realengine-runtime.exe`
- `BuildGame.bat`
- `BuildGame.ps1`

## Технологии

- Rust, Bevy 0.15, bevy_egui
- Luau via mlua
- rbx-dom: `rbx_binary`, `rbx_xml`
- Roblox Open Cloud Asset Delivery API
- reqwest + image для скачивания и декодирования текстур
- Serde / JSON и base64 для встроенного пакета игры

RealEngine переносит поддерживаемые данные в собственный runtime; он не запускает Roblox Player и пока не реализует полный Roblox Engine/API.
