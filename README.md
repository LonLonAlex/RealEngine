# RBX2EXE для Windows x64 на Rustudio

Ветка rustudio. Распакуйте RBX2EXE-Rustudio-Windows и откройте RBX2EXE.exe.
Выберите .rbxl или .rbxlx либо перетащите файл на программу. «Играть»
запускает Rustudio Player с Luau. «Создать EXE» сохраняет новый файл,
который при запуске открывает встроенный плейс. Существующие EXE защищены
от перезаписи. Конвертер и Roblox Player не требуются.

При экспорте можно выбрать отдельную папку ресурсов. Положите в неё только
файлы для распространения с числовыми именами, например 123.png, 456.mesh.
Один ID на файл. Вложенные папки пропускаются. Плейс и ресурсы извлекаются
во временную папку на время игры. Формат пакета не защищает их от чтения.
Запускайте только доверенные плейсы и EXE.

Командная строка PowerShell 7

    .\RBX2EXE.exe --export "C:\Games\Мир.rbxl" "C:\Games\Игра.exe" "C:\Games\assets"

Последний аргумент необязателен. При предпросмотре возможна загрузка ресурсов.
Игра включает RUSTUDIO_OFFLINE=1 для загрузчика ассетов. Базовый контент Studio,
облачные сервисы, авторизация и удалённые ресурсы автоматически не упаковываются.
При необходимости задайте RUSTUDIO_STUDIO_DIR с путём к установленной версии Studio.
Это не гарантия полной совместимости или блокировки всех сетевых вызовов.
Старый редактор C++ и его OAuth остаются в main.

## Сборка

Нужны Windows x64, Git, Python 3, PowerShell 7.3+, Rust stable MSVC,
Visual Studio с C++ и Windows SDK. Из корня репозитория выполните
`pwsh -File rustudio/build.ps1`. Папка upstream предназначена для
чистой копии исходников. Для повторной подготовки используйте свежий каталог.
Результат находится в dist. В этой ветке прежний корневой build.ps1
относится только к старому движку.

## Исходники и лицензия

Based on Rustudio by the Rustudio contributors, GPL-3.0-only. See LICENSE
in the distribution and retain the upstream copyright notices.
Upstream https://github.com/rustudio-org/rustudio/tree/560adf0084159505a94939c752dbe4f9b1ed5bae
RealEngine changes by LonLonAlex project, 2026-12-26, GPL-3.0-only.
Replaces the player entry point, adds launch arguments, file dialogs, EXE
packaging, asset extraction and Windows build tests. Corresponding source
is provided as RBX2EXE-Rustudio-Source in the same Actions run.
Extract integration.zip into a clean folder and rustudio-source.zip into
its upstream subfolder. For an unpacked source archive without Git metadata,
skip the Git revision check in build.ps1 and use the bundled upstream source.
