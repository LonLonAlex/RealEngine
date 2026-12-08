# RealEngine

**RealEngine** — самостоятельный 3D-редактор и игровой движок на Rust с интерфейсом, вдохновлённым Roblox Studio.

## RealEngine Studio 0.4.1

- 3D-сцена с сеткой, освещением и выделением объектов.
- Выбор деталей непосредственно щелчком в окне сцены или через Explorer.
- Инструменты Select, Move, Rotate и Scale; горячие клавиши 1–4.
- Камера: ПКМ + мышь — orbit, средняя кнопка — панорама, колесо — плавный zoom, WASD/QE — полёт, Shift — ускорение, F — фокус на выбранном объекте.
- Inspector: имя, Position, Orientation, Size, цвет и Anchored.
- Создание блоков, сфер, цилиндров и простого составного Player-рига.
- Режим Play с базовой гравитацией и процедурной анимацией конечностей персонажа.
- Script Editor со встроенным Luau-рантаймом и небольшим API объектов.
- Сохранение и открытие `.realproj`, включая геометрию и исходники скриптов.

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
- reqwest + image for asynchronous Roblox texture downloads
- Serde / JSON

RealEngine — самостоятельный движок, а не форк Roblox Studio.