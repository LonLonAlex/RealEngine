#[path = "../game_format.rs"]
mod game_format;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use bevy::prelude::{EulerRot, Mat3, Quat, Vec3};
use game_format::{GameGuiElement, GameObject, GamePackage, GeometryKind};
use rbx_dom_weak::{types::{Ref, Variant}, ustr, WeakDom};
use std::{
    collections::{HashMap, HashSet},
    env,
    fs::{self, File, OpenOptions},
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

const GAME_FOOTER: &[u8; 8] = b"REXGAME1";
const MAX_TEXTURE_BYTES: usize = 16 * 1024 * 1024;
const MAX_EMBEDDED_TEXTURES: usize = 256;

fn usage() {
    println!("RealEngine Compiler");
    println!();
    println!("Usage:");
    println!("  RealEngineCompiler.exe build <place.rbxl|place.rbxlx|model.rbxm|model.rbxmx> --runtime <RealEngineRuntime.exe> --output <Game.exe>");
    println!();
    println!("The compiler creates a standalone Windows executable by embedding the converted scene and downloaded public textures into the RealEngine runtime.");
}

fn read_vector3(instance: &rbx_dom_weak::Instance, property: &str) -> Option<Vec3> {
    match instance.properties.get(&ustr(property)) {
        Some(Variant::Vector3(value)) => Some(Vec3::new(value.x, value.y, value.z)),
        _ => None,
    }
}

fn read_color(instance: &rbx_dom_weak::Instance, property: &str, fallback: [f32; 4]) -> [f32; 4] {
    match instance.properties.get(&ustr(property)) {
        Some(Variant::Color3(value)) => [value.r, value.g, value.b, 1.0],
        Some(Variant::Color3uint8(value)) => [
            value.r as f32 / 255.0,
            value.g as f32 / 255.0,
            value.b as f32 / 255.0,
            1.0,
        ],
        _ => fallback,
    }
}

fn read_bool(instance: &rbx_dom_weak::Instance, property: &str, fallback: bool) -> bool {
    match instance.properties.get(&ustr(property)) {
        Some(Variant::Bool(value)) => *value,
        _ => fallback,
    }
}

fn read_string(instance: &rbx_dom_weak::Instance, property: &str) -> Option<String> {
    match instance.properties.get(&ustr(property)) {
        Some(Variant::String(value)) => Some(value.clone()),
        _ => None,
    }
}

fn read_asset_id(instance: &rbx_dom_weak::Instance, property: &str) -> Option<String> {
    let value = match instance.properties.get(&ustr(property)) {
        Some(Variant::ContentId(value)) => value.as_str().to_string(),
        Some(Variant::Content(value)) => value.as_uri()?.to_string(),
        Some(Variant::String(value)) => value.clone(),
        _ => return None,
    };
    let value = value.trim();
    let candidate = if let Some(rest) = value.strip_prefix("rbxassetid://") {
        rest
    } else if let Some((_, rest)) = value.split_once("id=") {
        rest
    } else if let Some((_, rest)) = value.rsplit_once('/') {
        rest
    } else {
        value
    };
    let digits: String = candidate
        .trim_start_matches('/')
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() || digits.parse::<u64>().unwrap_or(0) == 0 {
        None
    } else {
        Some(digits)
    }
}

fn read_transform(instance: &rbx_dom_weak::Instance) -> (Vec3, Quat) {
    let cframe = match instance.properties.get(&ustr("CFrame")) {
        Some(Variant::CFrame(value)) => Some(*value),
        Some(Variant::OptionalCFrame(Some(value))) => Some(*value),
        _ => None,
    };
    if let Some(cframe) = cframe {
        let matrix = Mat3::from_cols(
            Vec3::new(cframe.orientation.x.x, cframe.orientation.x.y, cframe.orientation.x.z),
            Vec3::new(cframe.orientation.y.x, cframe.orientation.y.y, cframe.orientation.y.z),
            Vec3::new(cframe.orientation.z.x, cframe.orientation.z.y, cframe.orientation.z.z),
        );
        return (
            Vec3::new(cframe.position.x, cframe.position.y, cframe.position.z),
            Quat::from_mat3(&matrix).normalize(),
        );
    }

    let position = read_vector3(instance, "Position").unwrap_or(Vec3::ZERO);
    let orientation = read_vector3(instance, "Orientation").unwrap_or(Vec3::ZERO);
    (
        position,
        Quat::from_euler(
            EulerRot::XYZ,
            orientation.x.to_radians(),
            orientation.y.to_radians(),
            orientation.z.to_radians(),
        ),
    )
}

fn geometry_kind(instance: &rbx_dom_weak::Instance) -> GeometryKind {
    match instance.properties.get(&ustr("Shape")) {
        Some(Variant::EnumItem(value)) if value.ty == "PartType" => match value.value {
            0 => GeometryKind::Sphere,
            2 => GeometryKind::Cylinder,
            _ => GeometryKind::Block,
        },
        Some(Variant::Enum(value)) => match value.to_u32() {
            0 => GeometryKind::Sphere,
            2 => GeometryKind::Cylinder,
            _ => GeometryKind::Block,
        },
        _ => GeometryKind::Block,
    }
}

fn is_part(class: &str) -> bool {
    matches!(
        class,
        "Part" | "MeshPart" | "UnionOperation" | "WedgePart" | "CornerWedgePart"
            | "TrussPart" | "SpawnLocation" | "Seat" | "VehicleSeat"
    )
}

fn read_place(path: &Path) -> Result<WeakDom, String> {
    let file = File::open(path).map_err(|e| format!("Cannot open input file: {e}"))?;
    let reader = BufReader::new(file);
    match path.extension().and_then(|v| v.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "rbxlx" | "rbxmx" => rbx_xml::from_reader_default(reader)
            .map_err(|e| format!("Roblox XML parse failed: {e}")),
        "rbxl" | "rbxm" => rbx_binary::from_reader(reader)
            .map_err(|e| format!("Roblox binary parse failed: {e}")),
        _ => Err("Supported inputs: .rbxl, .rbxlx, .rbxm, .rbxmx".to_string()),
    }
}

fn build_package(path: &Path) -> Result<GamePackage, String> {
    let dom = read_place(path)?;
    let mut objects = Vec::new();
    let mut gui = Vec::new();
    let mut script_names = Vec::new();
    let mut warnings = Vec::new();
    let mut part_indices = HashMap::<Ref, usize>::new();
    let mut texture_ids = HashSet::<String>::new();
    let mut unsupported_mesh_count = 0usize;

    for instance in dom.descendants() {
        let class = instance.class.as_str();
        if is_part(class) {
            let (position, rotation) = read_transform(instance);
            let size = read_vector3(instance, "Size").unwrap_or(Vec3::splat(2.0));
            let color = read_color(instance, "Color", [0.64, 0.64, 0.68, 1.0]);
            let texture = ["TextureID", "TextureId"]
                .iter()
                .find_map(|property| read_asset_id(instance, property));
            if let Some(id) = &texture {
                texture_ids.insert(id.clone());
            }
            if class != "Part" && class != "SpawnLocation" {
                unsupported_mesh_count += 1;
            }
            let index = objects.len();
            part_indices.insert(instance.referent(), index);
            objects.push(GameObject {
                name: if instance.name.is_empty() { class.to_string() } else { instance.name.clone() },
                class_name: class.to_string(),
                geometry: if class == "Part" { geometry_kind(instance) } else { GeometryKind::Block },
                position: position.to_array(),
                rotation: rotation.to_array(),
                half_size: (size * 0.5).max(Vec3::splat(0.025)).to_array(),
                color,
                anchored: read_bool(instance, "Anchored", true),
                texture_asset_id: texture,
                spawn_location: class == "SpawnLocation",
            });
            continue;
        }

        if matches!(class, "TextLabel" | "TextButton" | "TextBox" | "Frame" | "ImageLabel" | "ImageButton") {
            let fallback_text = if class == "Frame" { String::new() } else { instance.name.clone() };
            gui.push(GameGuiElement {
                class_name: class.to_string(),
                name: instance.name.clone(),
                text: read_string(instance, "Text").unwrap_or(fallback_text),
                text_color: read_color(instance, "TextColor3", [1.0, 1.0, 1.0, 1.0]),
                background_color: read_color(instance, "BackgroundColor3", [0.12, 0.14, 0.18, 0.92]),
                visible: read_bool(instance, "Visible", true),
            });
            if class == "ImageLabel" || class == "ImageButton" {
                if read_asset_id(instance, "Image").is_some() {
                    warnings.push(format!("GUI image '{}' is referenced but image layout/rendering is not implemented yet.", instance.name));
                }
            }
            continue;
        }

        if matches!(class, "Script" | "LocalScript" | "ModuleScript") {
            script_names.push(format!("{} / {}", class, instance.name));
        }
    }

    for instance in dom.descendants() {
        let class = instance.class.as_str();
        if !matches!(class, "Decal" | "Texture" | "SurfaceAppearance") {
            continue;
        }
        let Some(index) = part_indices.get(&instance.parent()).copied() else {
            continue;
        };
        if objects[index].texture_asset_id.is_some() {
            continue;
        }
        let properties: &[&str] = if class == "SurfaceAppearance" {
            &["ColorMap", "ColorMapContent"]
        } else {
            &["Texture", "TextureContent"]
        };
        if let Some(id) = properties.iter().find_map(|property| read_asset_id(instance, property)) {
            texture_ids.insert(id.clone());
            objects[index].texture_asset_id = Some(id);
        }
    }

    if objects.is_empty() && gui.is_empty() {
        return Err("No supported BasePart or GUI instances were found in this file.".to_string());
    }

    if unsupported_mesh_count > 0 {
        warnings.push(format!("{unsupported_mesh_count} MeshPart/Union/Wedge-like instances are currently exported as block proxies."));
    }
    if !script_names.is_empty() {
        warnings.push(format!("{} Roblox scripts were found but are not executed in this runtime yet. Roblox services/events need a compatibility layer.", script_names.len()));
    }
    if !gui.is_empty() {
        warnings.push("GUI elements are converted to a basic overlay. Exact Roblox UDim2 layout, fonts, images, input behavior and ScreenGui hierarchy are not fully reproduced yet.".to_string());
    }

    let mut package = GamePackage {
        format_version: 1,
        title: path.file_stem().and_then(|s| s.to_str()).unwrap_or("RobloxGame").to_string(),
        objects,
        gui,
        script_names,
        embedded_textures: HashMap::new(),
        warnings,
    };

    if !texture_ids.is_empty() {
        println!("Found {} unique texture asset IDs. Downloading them sequentially with 429 backoff...", texture_ids.len());
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(35))
            .user_agent("RealEngineCompiler/0.1 (+offline game build)")
            .build()
            .map_err(|e| format!("Cannot create HTTP client: {e}"))?;
        let cache_dir = texture_cache_dir();
        fs::create_dir_all(&cache_dir).map_err(|e| format!("Cannot create texture cache: {e}"))?;

        let mut ids: Vec<_> = texture_ids.into_iter().collect();
        ids.sort();
        for (index, id) in ids.iter().enumerate() {
            println!("Texture {}/{}: {}", index + 1, ids.len(), id);
            match download_texture(&client, id, &cache_dir) {
                Ok(bytes) => {
                    package.embedded_textures.insert(id.clone(), BASE64.encode(bytes));
                }
                Err(error) => {
                    package.warnings.push(format!("Texture {id} could not be embedded: {error}"));
                }
            }
            if index + 1 < ids.len() {
                thread::sleep(Duration::from_millis(900));
            }
        }
    }

    Ok(package)
}

fn texture_cache_dir() -> PathBuf {
    let root = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir);
    root.join("RealEngine").join("CompilerTextureCache")
}

fn request_with_rate_limit(
    client: &reqwest::blocking::Client,
    url: &str,
) -> Result<reqwest::blocking::Response, String> {
    for attempt in 0..5u32 {
        let response = client.get(url).header("Accept", "application/json, image/*, */*").send()
            .map_err(|e| format!("request failed: {e}"))?;
        if response.status().as_u16() == 429 {
            let retry_after = response.headers().get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(2u64.saturating_pow(attempt + 1));
            if attempt == 4 {
                return Err("Roblox rate-limited this asset after 5 attempts (HTTP 429). Try compiling later.".to_string());
            }
            let wait = retry_after.clamp(2, 45);
            println!("  Roblox returned 429; waiting {wait}s before retry...");
            thread::sleep(Duration::from_secs(wait));
            continue;
        }
        if !response.status().is_success() {
            return Err(format!("HTTP {} from {}", response.status(), url));
        }
        return Ok(response);
    }
    Err("request retry limit reached".to_string())
}

fn download_texture(
    client: &reqwest::blocking::Client,
    asset_id: &str,
    cache_dir: &Path,
) -> Result<Vec<u8>, String> {
    let cache_file = cache_dir.join(format!("{asset_id}.image"));
    if let Ok(bytes) = fs::read(&cache_file) {
        if image::load_from_memory(&bytes).is_ok() {
            return Ok(bytes);
        }
    }

    let metadata_url = format!("https://assetdelivery.roblox.com/v2/assetId/{asset_id}");
    let metadata_response = request_with_rate_limit(client, &metadata_url)?;
    let metadata: serde_json::Value = metadata_response.json()
        .map_err(|e| format!("invalid Asset Delivery JSON: {e}"))?;
    let locations = metadata.get("locations").and_then(serde_json::Value::as_array)
        .ok_or_else(|| "Asset Delivery response did not contain locations".to_string())?;

    let mut last_error = "Asset Delivery returned no usable CDN location".to_string();
    for location in locations {
        let Some(url) = location.get("location").and_then(serde_json::Value::as_str)
            .or_else(|| location.as_str()) else {
            continue;
        };
        if !url.starts_with("https://") {
            continue;
        }
        let response = request_with_rate_limit(client, url)?;
        let mut limited = response.take(MAX_TEXTURE_BYTES as u64 + 1);
        let mut bytes = Vec::new();
        limited.read_to_end(&mut bytes).map_err(|e| format!("CDN read failed: {e}"))?;
        if bytes.len() > MAX_TEXTURE_BYTES {
            last_error = "image exceeds 16 MB".to_string();
            continue;
        }
        if image::load_from_memory(&bytes).is_err() {
            last_error = "CDN response is not a supported image".to_string();
            continue;
        }
        let _ = fs::write(&cache_file, &bytes);
        return Ok(bytes);
    }
    Err(last_error)
}

fn parse_args() -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let mut args = env::args().skip(1);
    let Some(command) = args.next() else {
        usage();
        return Err("No command was supplied.".to_string());
    };
    if command == "--help" || command == "-h" {
        usage();
        std::process::exit(0);
    }
    if command != "build" {
        usage();
        return Err(format!("Unknown command: {command}"));
    }
    let input = args.next().ok_or_else(|| "Missing input .rbxl/.rbxlx/.rbxm/.rbxmx file.".to_string())?;
    let mut runtime = None;
    let mut output = None;
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(|| format!("Missing value for {flag}"))?;
        match flag.as_str() {
            "--runtime" => runtime = Some(PathBuf::from(value)),
            "--output" => output = Some(PathBuf::from(value)),
            _ => return Err(format!("Unknown option: {flag}")),
        }
    }
    Ok((
        PathBuf::from(input),
        runtime.ok_or_else(|| "Missing --runtime RealEngineRuntime.exe".to_string())?,
        output.ok_or_else(|| "Missing --output Game.exe".to_string())?,
    ))
}

fn main() {
    if let Err(error) = run() {
        eprintln!("\nBUILD FAILED: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let (input, runtime, output) = parse_args()?;
    if !input.is_file() {
        return Err(format!("Input file does not exist: {}", input.display()));
    }
    if !runtime.is_file() {
        return Err(format!("Runtime executable does not exist: {}", runtime.display()));
    }
    if output.exists() && fs::canonicalize(&output).ok() == fs::canonicalize(&runtime).ok() {
        return Err("Output path must not overwrite RealEngineRuntime.exe.".to_string());
    }

    println!("RealEngine Compiler 0.1");
    println!("Importing: {}", input.display());
    let package = build_package(&input)?;
    println!("Scene: {} objects, {} GUI elements, {} scripts detected, {} textures embedded.",
        package.objects.len(), package.gui.len(), package.script_names.len(), package.embedded_textures.len());

    let json = serde_json::to_vec(&package).map_err(|e| format!("Cannot serialize game package: {e}"))?;
    if json.len() > 1024 * 1024 * 1024 {
        return Err("Compiled game data exceeds 1 GiB.".to_string());
    }

    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("Cannot create output directory: {e}"))?;
    }
    fs::copy(&runtime, &output).map_err(|e| format!("Cannot copy runtime executable: {e}"))?;
    let mut file = OpenOptions::new().append(true).open(&output)
        .map_err(|e| format!("Cannot append game data: {e}"))?;
    file.write_all(&json).map_err(|e| format!("Cannot write game data: {e}"))?;
    file.write_all(&(json.len() as u64).to_le_bytes()).map_err(|e| format!("Cannot write package length: {e}"))?;
    file.write_all(GAME_FOOTER).map_err(|e| format!("Cannot write package footer: {e}"))?;
    file.sync_all().map_err(|e| format!("Cannot finalize output: {e}"))?;

    println!("\nSUCCESS: {}", output.display());
    println!("The output is a standalone Windows executable with the RealEngine runtime and embedded scene data.");
    for warning in package.warnings {
        println!("WARNING: {warning}");
    }
    Ok(())
}
