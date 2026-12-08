# RealEngine

**RealEngine** — самостоятельный 3D-редактор и игровой движок на Rust с интерфейсом, вдохновлённым Roblox Studio.

## RealEngine Studio 0.5.0

- 3D-сцена с сеткой, освещением и выделением объектов.
- Выбор деталей непосредственно щелчком в окне сцены или через Explorer.
- Инструменты Select, Move, Rotate и Scale; горячие клавиши 1–4.
- Камера: ПКМ + мышь — orbit, средняя кнопка — панорама, колесо — плавный zoom, WASD/QE — полёт, Shift — ускорение, F — фокус на выбранном объекте.
- Inspector: имя, Position, Orientation, Size, цвет и Anchored.
- Создание блоков, сфер, цилиндров и простого составного Player-рига.
- Режим Play с отдельным игровым персонажем, камерой от третьего лица, WASD, бегом на Shift, прыжком на Space и процедурным движением.
- В окне запуска можно указать Roblox username и Open Cloud API key: RealEngine загружает 3D-модель аватара с геометрией, аксессуарами и доступными текстурами.
- Script Editor со встроенным Luau-рантаймом и небольшим API объектов.
- Сохранение и открытие `.realproj`, включая геометрию и исходники скриптов.

## Игровой режим и Roblox-аватар

Нажми **Играть**, введи точный Roblox username и Open Cloud API key, затем нажми **Запустить**. Пока аватар загружается, появляется базовый R6-персонаж. После успешной загрузки он заменяется 3D-моделью Roblox с геометрией, надетыми аксессуарами и доступными текстурами.

Для 3D-аватара создай API key в [Roblox Creator Hub](https://create.roblox.com/dashboard/credentials) и включи разрешение **Thumbnails → Read**. Roblox ограничил неавторизованный доступ к Avatar 3D API с 23 марта 2026 года, поэтому одного username недостаточно. API key вводится в скрытое поле и используется только в памяти запущенного приложения: он не сохраняется в `.realproj` и не записывается в GitHub.

**Управление:** WASD — ходьба, Shift — бег, Space — прыжок, ПКМ + мышь — вращение камеры, колесо — изменение расстояния, **Стоп** — возврат в редактор.

Важно: Roblox Avatar 3D API отдаёт статическую OBJ-модель, а не скелет с AnimationController. Поэтому загружается внешний вид и аксессуары, но оригинальные Roblox-анимации пока не переносятся; на загруженной модели работает процедурное движение всего персонажа. У базового R6-манекена конечности двигаются отдельно. Физика игрока пока ограничена полом сцены — столкновения со всеми импортированными деталями ещё не реализованы.
## Roblox Studio plugin: Export for RealEngine

Repository path: `studio-plugin/RealEngineExporter.lua`.

This Studio plugin adds a **RealEngine** toolbar button. It selects archivable top-level contents from Workspace, ReplicatedStorage, ServerStorage, ServerScriptService, StarterGui, StarterPack, StarterPlayer, Lighting, SoundService, and Teams, then uses Studio's save-selection dialog to save them as `RealEngine_Export.rbxm`. The plugin restores the user's previous selection afterward. In RealEngine, use **Импорт Roblox Place (.rbxl/.rbxlx)** and select the generated `.rbxm`.

### Install as a local plugin

1. Open Roblox Studio and create a temporary `Script` in `ServerStorage`.
2. Copy the contents of `studio-plugin/RealEngineExporter.lua` into that Script.
3. Select the Script in Explorer, then choose **Plugins → Save as Local Plugin**.
4. Save it, then remove the temporary Script from ServerStorage. The plugin will appear in Studio's Plugins toolbar.
5. Click the RealEngine export button and choose where to save `RealEngine_Export.rbxm`.

**Important:** this plugin exports editable Roblox instances as an `.rbxm` model for transfer into RealEngine. It does **not** compile a Roblox experience into a standalone Windows `.exe`. Roblox Studio's documented local export formats are `.rbxl` and `.rbxlx`; Studio plugins can save a selected model, but cannot package Roblox's proprietary Player/runtime into a standalone executable. RealEngine would need its own compatible runtime and build/package system, and Roblox-specific services/scripts/assets would need conversion or reimplementation.

## Импорт из Roblox Studio

В Roblox Studio выбери **File → Save to File** (или **Download a Copy**) и сохрани place как `.rbxlx` или `.rbxl`. В RealEngine нажми **Импорт Roblox Place (.rbxl/.rbxlx)** и выбери этот файл.

Также можно импортировать модели `.rbxm` и `.rbxmx`.

Текущая версия переносит стандартные BasePart-подобные объекты, их Position/CFrame, Size, Color и Anchored. `Part` поддерживает Block, Ball и Cylinder. Исходники `Script`, `LocalScript` и `ModuleScript` копируются в Script Editor как Luau-документы.

### Текстуры и производительность

- Импортёр читает `MeshPart.TextureID`, `SurfaceAppearance.ColorMap`, а также дочерние `Decal` и `Texture` с указанием исходной стороны детали.
- Публичные числовые Roblox asset ID скачиваются через Asset Delivery v2: сначала получается временный CDN URL, затем загружаются байты изображения. Для совместимости остаются резервные legacy endpoints. Запросы выполняются в фоне, не блокируя редактор. Повторные загрузки берутся из дискового кэша `%LOCALAPPDATA%/RealEngine/Cache/RobloxTextures`.
- Исходные файлы сохраняются в кэше, а предпросмотр ограничивается размером 2048×2048 для экономии видеопамяти. Строка состояния показывает число HTTP-запросов, а при ошибке — первую причину (например, TLS, DNS, HTTP 403/404 или неверный ответ).
- Примитивные Mesh и одинаковые материалы переиспользуются; Explorer рисует только видимые строки, Edit mode не запускает симуляцию, realtime shadows выключены для тяжёлых миров.

Roblox может не отдавать приватные, удалённые или ограниченные права доступа ассеты. Такие ID останутся без изображения. Полная совместимость с `rbxasset://`, тайлингом Roblox Texture, UV-развёртками и картами Normal/Roughness/Metalness пока не реализована.

Ограничения импорта: MeshPart, UnionOperation, WedgePart, CornerWedgePart, TrussPart, SpawnLocation и Seat пока показываются как блоки-прокси без исходной геометрии; Terrain, эффекты, UI, constraints, joints, модели/папки и полная иерархия пока не воспроизводятся один-в-один. Roblox API (`game`, `workspace`, Services, RemoteEvents и т. п.) не является совместимым API RealEngine, поэтому перенесённые скрипты нужно адаптировать.

После импорта сохрани сцену как `.realproj`. **Текущий workflow собирает редактор RealEngine.exe; отдельная упаковка импортированной игры в самостоятельный Game.exe — следующий этап и пока не реализована.**

## Сборка

Для локальной сборки нужен установленный Rust:

```powershell
cargo build --release
```

Windows executable: `target/release/RealEngine.exe`.

## GitHub Actions

Сборка запускается **только вручную**: открой **Actions → Build RealEngine → Run workflow**. Push в `main` не запускает компиляцию.

Успешная Windows x64 сборка публикует артефакт `RealEngine-windows-x64` в разделе Artifacts этого запуска.

## Технологии

- Rust
- Bevy 0.15
- bevy_egui
- Luau via mlua
- rbx-dom (`rbx_binary`, `rbx_xml`) for Roblox place parsing
- reqwest + image for Roblox texture and avatar downloads
- OBJ parsing for Roblox avatar geometry
- Serde / JSON

RealEngine — самостоятельный движок, а не форк Roblox Studio.