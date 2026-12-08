# RealEngine

**RealEngine** — самостоятельный 3D-редактор и игровой движок на Rust с интерфейсом, вдохновлённым Roblox Studio.

## RealEngine Studio 0.2.0

- 3D-сцена с сеткой, освещением и выделением объектов.
- Выбор деталей непосредственно щелчком в окне сцены или через Explorer.
- Инструменты Select, Move, Rotate и Scale; горячие клавиши 1–4.
- Перетаскивание выбранной детали мышью, привязка перемещения к сетке.
- Камера: ПКМ + мышь — orbit, средняя кнопка — панорама, колесо — плавный zoom, WASD/QE — полёт, Shift — ускорение, F — фокус на выбранном объекте.
- Inspector: имя, Position, Orientation, Size, цвет и Anchored.
- Создание блоков, сфер, цилиндров и простого составного Player-рига.
- Режим Play с базовой гравитацией и процедурным циклом движения рук и ног персонажа.
- Script Editor с исполнением скриптов на **Luau**.
- API скриптов: `spawn_block(x, y, z)`, `set_object_position(id, x, y, z)`, `set_object_color(id, r, g, b)`, `set_anchored(id, value)` и `print(...)`.
- Сохранение и открытие `.realproj`, включая геометрию, риг-подсказки и исходники скриптов.

## Пример Luau

```lua
print("Hello from RealEngine!")
local block = spawn_block(0, 3, 0)
set_object_color(1, 0.2, 0.8, 1)
```

ID объекта отображается внизу панели Properties. Скриптовый API пока небольшой и будет расширяться.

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
- Serde / JSON

RealEngine — самостоятельный движок. Он не загружает Roblox-проекты и пока не реализует полный API Roblox Studio, импорт внешних моделей и скелетную анимацию.