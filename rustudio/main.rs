// SPDX-License-Identifier: GPL-3.0-only
// RealEngine modifications to rustudio-player's entry point, 2026-12-26.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::{env, fs::{self, File}, io::{self, Read, Seek, SeekFrom, Write}, path::{Path, PathBuf}};
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};

#[global_allocator]
static ALLOC: rustudio_core::profiler::alloc::CountingAlloc = rustudio_core::profiler::alloc::CountingAlloc;

const MAGIC: &[u8; 16] = b"RBX2EXE-RUST-001";
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn record(out: &mut File, path: &Path) -> Result<()> {
    let mut src = File::open(path)?;
    let n = src.metadata()?.len();
    if n == 0 { return Err(format!("Пустой файл {}", path.display()).into()); }
    out.write_all(&n.to_le_bytes())?;
    if io::copy(&mut src, out)? != n { return Err("Размер файла изменился".into()); }
    Ok(())
}

fn export(player: &Path, place: &Path, dst: &Path, assets: Option<&Path>) -> Result<()> {
    if !dst.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        return Err("Укажите имя с расширением .exe".into());
    }
    let xml = match place.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase().as_str() {
        "rbxlx" => true, "rbxl" => false, _ => return Err("Нужен .rbxl или .rbxlx".into()),
    };
    let mut tmp = tempfile::NamedTempFile::new_in(dst.parent().unwrap_or(Path::new(".")))?;
    let out = tmp.as_file_mut();
    let offset = io::copy(&mut File::open(player)?, out)?;
    out.write_all(&[xml as u8])?;
    record(out, place)?;
    let mut ids = std::collections::HashSet::new();
    if let Some(dir) = assets {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() { continue; }
            let name = entry.file_name();
            let id: u64 = name.to_string_lossy().split('.').next().unwrap_or("").parse()
                .map_err(|_| format!("Ожидается числовой ID ресурса в имени {:?}", name))?;
            if id == 0 || !ids.insert(id) { return Err(format!("Неверный или повторный ID {id}").into()); }
            out.write_all(&id.to_le_bytes())?;
            record(out, &entry.path())?;
        }
    }
    out.write_all(&offset.to_le_bytes())?;
    out.write_all(MAGIC)?;
    out.sync_all()?;
    tmp.persist_noclobber(dst).map_err(|e| format!("Выберите новое имя EXE. {}", e.error))?;
    Ok(())
}

fn number(src: &mut impl Read) -> io::Result<u64> {
    let mut b = [0; 8];
    src.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

fn extract(src: &mut io::Take<File>, dst: &Path) -> Result<()> {
    let n = number(src)?;
    if n == 0 || n > src.limit() { return Err("Повреждён размер записи".into()); }
    if io::copy(&mut src.take(n), &mut File::create_new(dst)?)? != n {
        return Err("Оборванный пакет".into());
    }
    Ok(())
}

fn unpack(exe: &Path) -> Result<Option<(tempfile::TempDir, PathBuf)>> {
    let mut f = File::open(exe)?;
    let end = f.seek(SeekFrom::End(-24))?;
    let offset = number(&mut f)?;
    let mut magic = [0; 16];
    f.read_exact(&mut magic)?;
    if &magic != MAGIC { return Ok(None); }
    if offset >= end { return Err("Повреждён пакет".into()); }
    f.seek(SeekFrom::Start(offset))?;
    let mut src = f.take(end - offset);
    let mut format = [0];
    src.read_exact(&mut format)?;
    let tmp = tempfile::tempdir()?;
    let place = tmp.path().join(match format[0] {
        0 => "game.rbxl", 1 => "game.rbxlx", _ => return Err("Неизвестный формат".into()),
    });
    extract(&mut src, &place)?;
    while src.limit() != 0 {
        let id = number(&mut src)?;
        extract(&mut src, &tmp.path().join(id.to_string()))?;
    }
    Ok(Some((tmp, place)))
}

fn play(path: &Path) -> Result<()> {
    rustudio_player::player_app::run_with_args(vec!["RBX2EXE".into(), path.to_string_lossy().into_owned()])?;
    Ok(())
}

fn run() -> Result<()> {
    let exe = env::current_exe()?;
    if let Some((tmp, place)) = unpack(&exe)? {
        env::set_var("RUSTUDIO_LOCAL_ASSETS", tmp.path());
        env::set_var("RUSTUDIO_OFFLINE", "1");
        if env::args_os().nth(1).is_some_and(|a| a == "--check-package") {
            rustudio_core::doc::Document::open(&place)
                .map_err(|e| format!("Не удалось открыть плейс: {e}"))?;
            return Ok(());
        }
        return play(&place);
    }
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--export") {
        if !(3..=4).contains(&args.len()) { return Err("--export PLACE OUTPUT.exe [ASSETS]".into()); }
        return export(&exe, Path::new(&args[1]), Path::new(&args[2]), args.get(3).map(Path::new));
    }
    if args.first().is_some_and(|a| a == "--no-render" || a == "--headless") {
        rustudio_player::player_app::run()?;
        return Ok(());
    }
    let place = if let Some(p) = args.first() { PathBuf::from(p) } else {
        let Some(p) = FileDialog::new().set_title("RBX2EXE • Открыть плейс")
            .add_filter("Roblox", &["rbxl", "rbxlx"]).pick_file() else { return Ok(()) };
        p
    };
    match MessageDialog::new().set_title("RBX2EXE • Rustudio")
        .set_description(format!("{}\n\nСоздать EXE?\nДа — сохранить игру в EXE.\nНет — запустить плейс сейчас.", place.display()))
        .set_buttons(MessageButtons::YesNoCancel).show() {
        MessageDialogResult::Yes => (),
        MessageDialogResult::No => return play(&place),
        _ => return Ok(()),
    }
    let assets = if MessageDialog::new().set_title("RBX2EXE")
        .set_description("Добавить папку локальных ресурсов? Файлы должны называться по ID, например 123.png или 456.mesh. В EXE попадут все файлы верхнего уровня.")
        .set_buttons(MessageButtons::YesNo).show() == MessageDialogResult::Yes {
        let Some(d) = FileDialog::new().pick_folder() else { return Ok(()) };
        Some(d)
    } else { None };
    let name = place.with_extension("exe");
    if let Some(dst) = FileDialog::new().add_filter("Windows", &["exe"])
        .set_file_name(name.file_name().unwrap_or_default().to_string_lossy().as_ref()).save_file() {
        export(&exe, &place, &dst, assets.as_deref())?;
        MessageDialog::new().set_title("EXE создан").set_description(dst.display().to_string()).show();
    }
    Ok(())
}

fn main() {
    rustudio_core::profiler::alloc::CountingAlloc::mark_installed();
    if let Err(e) = run() {
        eprintln!("{e}");
        if env::var_os("CI").is_none() {
            MessageDialog::new().set_level(MessageLevel::Error).set_title("RBX2EXE").set_description(e.to_string()).show();
        }
        std::process::exit(1);
    }
}

#[test]
fn package_round_trip() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let player = dir.join("player.exe");
    fs::write(&player, [0; 64])?;
    assert!(unpack(&player)?.is_none());
    let assets = dir.join("assets");
    fs::create_dir(&assets)?;
    fs::write(assets.join("123.png"), b"texture")?;
    for ext in ["rbxl", "rbxlx"] {
        let src = dir.join(format!("Тест №1.{ext}"));
        let dst = dir.join(format!("{ext}.exe"));
        fs::write(&src, b"place")?;
        export(&player, &src, &dst, Some(&assets))?;
        assert!(export(&player, &src, &dst, None).is_err());
        let (tmp, place) = unpack(&dst)?.unwrap();
        assert_eq!(place.extension().unwrap(), ext);
        assert_eq!(fs::read(place)?, b"place");
        assert_eq!(fs::read(tmp.path().join("123"))?, b"texture");
        let mut f = fs::OpenOptions::new().write(true).open(&dst)?;
        f.seek(SeekFrom::Start(65))?;
        f.write_all(&u64::MAX.to_le_bytes())?;
        assert!(unpack(&dst).is_err());
    }
    Ok(())
}
