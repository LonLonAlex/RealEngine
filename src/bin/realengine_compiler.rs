#[path = "../game_format.rs"]
mod game_format;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use bevy::prelude::{EulerRot, Mat3, Quat, Vec3};
use game_format::{GameAvatar, GameGuiElement, GameObject, GamePackage, GameScript, GameTexture, GeometryKind};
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
    println!("The compiler embeds supported scene data, GUI layout, Luau source and authenticated image assets into RealEngine Runtime.");
    println!("For authenticated Roblox textures, set RE_ASSET_API_KEY to an Open Cloud key with legacy-asset:manage and asset access.");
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

fn read_float(instance: &rbx_dom_weak::Instance, property: &str, fallback: f32) -> f32 {
    match instance.properties.get(&ustr(property)) {
        Some(Variant::Float32(value)) => *value,
        Some(Variant::Float64(value)) => *value as f32,
        Some(Variant::Int32(value)) => *value as f32,
        Some(Variant::Int64(value)) => *value as f32,
        _ => fallback,
    }
}

fn read_int(instance: &rbx_dom_weak::Instance, property: &str, fallback: i32) -> i32 {
    match instance.properties.get(&ustr(property)) {
        Some(Variant::Int32(value)) => *value,
        Some(Variant::Int64(value)) => *value as i32,
        Some(Variant::EnumItem(value)) => value.value as i32,
        Some(Variant::Enum(value)) => value.to_u32() as i32,
        _ => fallback,
    }
}

fn read_udim(instance: &rbx_dom_weak::Instance, property: &str, fallback: [f32; 2]) -> [f32; 2] {
    match instance.properties.get(&ustr(property)) {
        Some(Variant::UDim(value)) => [value.scale, value.offset as f32],
        _ => fallback,
    }
}

fn read_udim2(instance: &rbx_dom_weak::Instance, property: &str, fallback: [f32; 4]) -> [f32; 4] {
    match instance.properties.get(&ustr(property)) {
        Some(Variant::UDim2(value)) => [
            value.x.scale,
            value.x.offset as f32,
            value.y.scale,
            value.y.offset as f32,
        ],
        _ => fallback,
    }
}

fn read_vector2(instance: &rbx_dom_weak::Instance, property: &str, fallback: [f32; 2]) -> [f32; 2] {
    match instance.properties.get(&ustr(property)) {
        Some(Variant::Vector2(value)) => [value.x, value.y],
        _ => fallback,
    }
}

fn read_gui_string(instance: &rbx_dom_weak::Instance, property: &str) -> String {
    match instance.properties.get(&ustr(property)) {
        Some(Variant::String(value)) => value.clone(),
        _ => String::new(),
    }
}

fn is_gui_object(class: &str) -> bool {
    matches!(
        class,
        "Frame" | "ScrollingFrame" | "TextLabel" | "TextButton" | "TextBox"
            | "ImageLabel" | "ImageButton" | "CanvasGroup" | "VideoFrame"
            | "ViewportFrame"
    )
}

fn build_package(path: &Path, api_key: Option<&str>, avatar_username: Option<&str>) -> Result<GamePackage, String> {
    let dom = read_place(path)?;
    let mut objects = Vec::new();
    let mut gui = Vec::<GameGuiElement>::new();
    let mut scripts = Vec::<GameScript>::new();
    let mut warnings = Vec::new();
    let mut part_indices = HashMap::<Ref, usize>::new();
    let mut gui_indices = HashMap::<Ref, usize>::new();
    let mut texture_ids = HashSet::<String>::new();
    let mut unsupported_mesh_count = 0usize;
    let mut unsupported_gui_count = 0usize;

    for instance in dom.descendants() {
        let class = instance.class.as_str();

        if is_part(class) {
            let (position, rotation) = read_transform(instance);
            let size = read_vector3(instance, "Size").unwrap_or(Vec3::splat(2.0));
            let transparency = read_float(instance, "Transparency", 0.0).clamp(0.0, 1.0);
            let mut color = read_color(instance, "Color", [0.64, 0.64, 0.68, 1.0]);
            color[3] = 1.0 - transparency;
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
                transparency,
                anchored: read_bool(instance, "Anchored", true),
                texture_asset_id: texture,
                normal_texture_id: None,
                roughness_texture_id: None,
                metalness_texture_id: None,
                face_textures: Vec::new(),
                spawn_location: class == "SpawnLocation",
            });
            continue;
        }

        if class == "ScreenGui" || is_gui_object(class) {
            let is_screen_gui = class == "ScreenGui";
            let parent_index = gui_indices.get(&instance.parent()).copied();
            let inherited_order = parent_index
                .and_then(|index| gui.get(index).map(|item| item.display_order))
                .unwrap_or(0);
            let display_order = if is_screen_gui {
                read_int(instance, "DisplayOrder", 0)
            } else {
                inherited_order
            };
            let image = if matches!(class, "ImageLabel" | "ImageButton") {
                ["Image", "ImageContent"].iter().find_map(|property| read_asset_id(instance, property))
            } else {
                None
            };
            if let Some(id) = &image {
                texture_ids.insert(id.clone());
            }
            if matches!(class, "ScrollingFrame" | "VideoFrame" | "ViewportFrame") {
                unsupported_gui_count += 1;
            }
            if !is_screen_gui && read_float(instance, "Rotation", 0.0).abs() > 0.001 {
                warnings.push(format!("GUI object '{}' uses Rotation; rotated GUI drawing is not yet supported.", instance.name));
            }

            let element = GameGuiElement {
                class_name: class.to_string(),
                name: instance.name.clone(),
                parent_index,
                is_screen_gui,
                enabled: read_bool(instance, "Enabled", true),
                position: if is_screen_gui { [0.0, 0.0, 0.0, 0.0] } else { read_udim2(instance, "Position", [0.0, 0.0, 0.0, 0.0]) },
                size: if is_screen_gui { [1.0, 0.0, 1.0, 0.0] } else { read_udim2(instance, "Size", [0.0, 100.0, 0.0, 30.0]) },
                anchor_point: read_vector2(instance, "AnchorPoint", [0.0, 0.0]),
                padding: [0.0; 8],
                layout_mode: 0,
                layout_padding: [0.0, 0.0],
                layout_horizontal_alignment: 0,
                layout_vertical_alignment: 0,
                layout_order: read_int(instance, "LayoutOrder", 0),
                corner_radius: [0.0, 0.0],
                rotation: read_float(instance, "Rotation", 0.0),
                z_index: read_int(instance, "ZIndex", 1),
                display_order,
                visible: read_bool(instance, "Visible", true),
                background_color: read_color(instance, "BackgroundColor3", [0.0, 0.0, 0.0, 1.0]),
                background_transparency: read_float(instance, "BackgroundTransparency", if matches!(class, "Frame" | "ScrollingFrame" | "TextButton" | "TextBox" | "CanvasGroup") { 0.0 } else { 1.0 }).clamp(0.0, 1.0),
                border_color: read_color(instance, "BorderColor3", [0.1, 0.1, 0.1, 1.0]),
                border_size: read_int(instance, "BorderSizePixel", 1).max(0) as f32,
                text: read_gui_string(instance, "Text"),
                text_color: read_color(instance, "TextColor3", [1.0, 1.0, 1.0, 1.0]),
                text_transparency: read_float(instance, "TextTransparency", 0.0).clamp(0.0, 1.0),
                text_size: read_float(instance, "TextSize", 14.0).clamp(6.0, 128.0),
                text_x_alignment: read_int(instance, "TextXAlignment", 0),
                text_y_alignment: read_int(instance, "TextYAlignment", 1),
                text_wrapped: read_bool(instance, "TextWrapped", false),
                text_scaled: read_bool(instance, "TextScaled", false),
                image_asset_id: image,
                image_transparency: read_float(instance, "ImageTransparency", 0.0).clamp(0.0, 1.0),
            };
            let index = gui.len();
            gui.push(element);
            gui_indices.insert(instance.referent(), index);
            continue;
        }

        if matches!(class, "Script" | "LocalScript" | "ModuleScript") {
            if let Some(Variant::String(source)) = instance.properties.get(&ustr("Source")) {
                scripts.push(GameScript {
                    class_name: class.to_string(),
                    name: instance.name.clone(),
                    source: source.clone(),
                });
            } else {
                warnings.push(format!("Script '{}' has no readable Source property and was not embedded.", instance.name));
            }
            continue;
        }

        if matches!(
            class,
            "UIGridLayout" | "UIGradient" | "UIScale" | "UIAspectRatioConstraint"
                | "UISizeConstraint" | "UITextSizeConstraint"
        ) {
            unsupported_gui_count += 1;
        }
    }

    // Attach every direct Decal/Texture and SurfaceAppearance map to its owning BasePart.
    for instance in dom.descendants() {
        let class = instance.class.as_str();
        if !matches!(class, "Decal" | "Texture" | "SurfaceAppearance") {
            continue;
        }
        let Some(index) = part_indices.get(&instance.parent()).copied() else {
            continue;
        };

        if class == "SurfaceAppearance" {
            if let Some(id) = ["ColorMap", "ColorMapContent"]
                .iter()
                .find_map(|property| read_asset_id(instance, property))
            {
                texture_ids.insert(id.clone());
                if objects[index].texture_asset_id.is_none() {
                    objects[index].texture_asset_id = Some(id);
                }
            }
            if let Some(id) = ["NormalMap", "NormalMapContent"]
                .iter()
                .find_map(|property| read_asset_id(instance, property))
            {
                texture_ids.insert(id.clone());
                objects[index].normal_texture_id = Some(id);
            }
            if let Some(id) = ["RoughnessMap", "RoughnessMapContent"]
                .iter()
                .find_map(|property| read_asset_id(instance, property))
            {
                texture_ids.insert(id.clone());
                objects[index].roughness_texture_id = Some(id);
            }
            if let Some(id) = ["MetalnessMap", "MetalnessMapContent"]
                .iter()
                .find_map(|property| read_asset_id(instance, property))
            {
                texture_ids.insert(id.clone());
                objects[index].metalness_texture_id = Some(id);
            }
        } else if let Some(id) = ["Texture", "TextureContent"]
            .iter()
            .find_map(|property| read_asset_id(instance, property))
        {
            texture_ids.insert(id.clone());
            objects[index].face_textures.push(GameTexture {
                asset_id: id,
                face: read_int(instance, "Face", 1),
                tiled: class == "Texture",
                studs_per_tile_u: read_float(instance, "StudsPerTileU", 2.0).max(0.01),
                studs_per_tile_v: read_float(instance, "StudsPerTileV", 2.0).max(0.01),
                color: read_color(instance, "Color3", [1.0, 1.0, 1.0, 1.0]),
                transparency: read_float(instance, "Transparency", 0.0).clamp(0.0, 1.0),
            });
        }
    }

    // Apply common layout/styling instances to their parent GuiObject.
    for instance in dom.descendants() {
        let class = instance.class.as_str();
        let Some(parent_index) = gui_indices.get(&instance.parent()).copied() else {
            continue;
        };
        let parent = &mut gui[parent_index];
        match class {
            "UIListLayout" => {
                let fill = read_int(instance, "FillDirection", 1);
                parent.layout_mode = if fill == 0 { 2 } else { 1 };
                parent.layout_padding = read_udim(instance, "Padding", [0.0, 0.0]);
                parent.layout_horizontal_alignment = read_int(instance, "HorizontalAlignment", 0);
                parent.layout_vertical_alignment = read_int(instance, "VerticalAlignment", 0);
            }
            "UIPadding" => {
                let left = read_udim(instance, "PaddingLeft", [0.0, 0.0]);
                let top = read_udim(instance, "PaddingTop", [0.0, 0.0]);
                let right = read_udim(instance, "PaddingRight", [0.0, 0.0]);
                let bottom = read_udim(instance, "PaddingBottom", [0.0, 0.0]);
                parent.padding = [left[0], left[1], top[0], top[1], right[0], right[1], bottom[0], bottom[1]];
            }
            "UICorner" => {
                parent.corner_radius = read_udim(instance, "CornerRadius", [0.0, 0.0]);
            }
            "UIStroke" => {
                parent.border_color = read_color(instance, "Color", parent.border_color);
                parent.border_size = read_float(instance, "Thickness", parent.border_size).max(0.0);
            }
            _ => {}
        }
    }

    if objects.is_empty() && gui.is_empty() {
        return Err("No supported BasePart or ScreenGui/GuiObject instances were found in this file.".to_string());
    }

    if unsupported_mesh_count > 0 {
        warnings.push(format!("{unsupported_mesh_count} MeshPart/Union/Wedge-like instances are still exported as block proxies; original mesh geometry and UVs are not yet imported."));
    }
    if unsupported_gui_count > 0 {
        warnings.push(format!("{unsupported_gui_count} UIGridLayout, UIGradient, UIScale or constraint objects are not yet reproduced exactly."));
    }
    if !scripts.is_empty() {
        warnings.push(format!("{} Luau scripts were embedded. Only the documented RealEngine runtime API is currently provided; Roblox game services and events are not fully emulated.", scripts.len()));
    }
    let normal_map_count = objects.iter().filter(|object| object.normal_texture_id.is_some()).count();
    if normal_map_count > 0 {
        warnings.push(format!(
            "{} SurfaceAppearance NormalMap assets were found and embedded when accessible, but are not yet applied because the current runtime meshes do not have generated tangent vectors.",
            normal_map_count
        ));
    }
    let face_texture_count = objects.iter().map(|object| object.face_textures.len()).sum::<usize>();
    if face_texture_count > 0 {
        warnings.push(format!(
            "{} Decal/Texture face overlays were found. Face placement is approximated; Roblox Texture tiling (StudsPerTileU/V) is not yet reproduced exactly.",
            face_texture_count
        ));
    }

    let mut package = GamePackage {
        format_version: 3,
        title: path.file_stem().and_then(|s| s.to_str()).unwrap_or("RobloxGame").to_string(),
        objects,
        gui,
        scripts,
        avatar: None,
        embedded_textures: HashMap::new(),
        warnings,
    };

    let cache_dir = texture_cache_dir();
    if !texture_ids.is_empty() {
        if let Some(api_key) = api_key.filter(|key| !key.trim().is_empty()) {
            println!("Found {} unique texture/image assets. Downloading sequentially through authenticated Roblox Open Cloud Asset Delivery...", texture_ids.len());
            let client = reqwest::blocking::Client::builder()
                .connect_timeout(Duration::from_secs(12))
                .timeout(Duration::from_secs(45))
                .user_agent("RealEngineCompiler/0.2")
                .build()
                .map_err(|e| format!("Cannot create HTTP client: {e}"))?;
            fs::create_dir_all(&cache_dir).map_err(|e| format!("Cannot create texture cache: {e}"))?;

            let mut ids: Vec<_> = texture_ids.into_iter().collect();
            ids.sort();
            if ids.len() > MAX_EMBEDDED_TEXTURES {
                package.warnings.push(format!(
                    "Found {} texture references; embedded at most {} in this build to keep the EXE size bounded.",
                    ids.len(),
                    MAX_EMBEDDED_TEXTURES
                ));
                ids.truncate(MAX_EMBEDDED_TEXTURES);
            }
            for (index, id) in ids.iter().enumerate() {
                println!("Texture {}/{}: {}", index + 1, ids.len(), id);
                match download_texture(&client, id, &cache_dir, api_key) {
                    Ok(bytes) => {
                        package.embedded_textures.insert(id.clone(), BASE64.encode(bytes));
                    }
                    Err(error) => {
                        let stop_batch = error.contains("HTTP 401")
                            || error.contains("HTTP 403")
                            || error.contains("HTTP 429");
                        package.warnings.push(format!("Texture {id} could not be embedded: {error}"));
                        if stop_batch {
                            let remaining = ids.len().saturating_sub(index + 1);
                            if remaining > 0 {
                                package.warnings.push(format!(
                                    "Stopped the remaining {remaining} texture requests to avoid repeated authorization/rate-limit failures."
                                ));
                            }
                            break;
                        }
                    }
                }
                if index + 1 < ids.len() {
                    thread::sleep(Duration::from_millis(1100));
                }
            }
        } else {
            package.warnings.push(format!(
                "{} textures/images were found, but Roblox now requires authenticated Asset Delivery for many assets. Set RE_ASSET_API_KEY to an Open Cloud key with legacy-asset:manage and access to those assets before building.",
                texture_ids.len()
            ));
        }
    }

    if let Some(username) = avatar_username.filter(|name| !name.trim().is_empty()) {
        if let Some(api_key) = api_key.filter(|key| !key.trim().is_empty()) {
            println!("Loading Roblox 3D avatar for @{}...", username.trim());
            let client = reqwest::blocking::Client::builder()
                .connect_timeout(Duration::from_secs(12))
                .timeout(Duration::from_secs(60))
                .user_agent("RealEngineCompiler/0.3")
                .build()
                .map_err(|e| format!("Cannot create avatar HTTP client: {e}"))?;
            fs::create_dir_all(&cache_dir).map_err(|e| format!("Cannot create avatar cache: {e}"))?;
            match download_roblox_avatar(&client, username, api_key, &cache_dir) {
                Ok((avatar, avatar_textures)) => {
                    let avatar_texture_count = avatar_textures.len();
                    for (hash, bytes) in avatar_textures {
                        package.embedded_textures.insert(hash, BASE64.encode(bytes));
                    }
                    package.warnings.push(format!(
                        "Embedded static 3D avatar for @{} (UserId {}, {} textures). Original Roblox skeletal animations are not included by Avatar 3D API.",
                        avatar.username, avatar.user_id, avatar_texture_count
                    ));
                    println!("Avatar ready: @{} ({} textures).", avatar.username, avatar_texture_count);
                    package.avatar = Some(avatar);
                }
                Err(error) => {
                    package.warnings.push(format!("Could not embed Roblox avatar @{}: {error}. A fallback R6 character will be used.", username.trim()));
                    println!("Avatar download skipped: {error}");
                }
            }
        } else {
            package.warnings.push(format!(
                "Roblox avatar @{} was requested, but no Open Cloud key was provided. Enable Thumbnails: Read and legacy-asset:manage and enter the key to embed the avatar.",
                username.trim()
            ));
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
    api_key: Option<&str>,
) -> Result<reqwest::blocking::Response, String> {
    for attempt in 0..6u32 {
        let mut request = client
            .get(url)
            .header("Accept", "application/json, image/*, */*");
        if let Some(key) = api_key.filter(|value| !value.trim().is_empty()) {
            request = request.header("x-api-key", key.trim());
        }
        let response = request.send().map_err(|e| format!("request failed: {e}"))?;
        if response.status().as_u16() == 429 {
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or_else(|| 2u64.saturating_pow(attempt + 1));
            drop(response);
            if attempt == 5 {
                return Err("Roblox returned HTTP 429 on all six attempts. Stop compiling for a while and try again later.".to_string());
            }
            let wait = retry_after.clamp(2, 60);
            println!("  Roblox returned HTTP 429; waiting {wait}s (attempt {}/{})...", attempt + 1, 6);
            thread::sleep(Duration::from_secs(wait));
            continue;
        }
        if response.status().as_u16() == 401 {
            return Err("HTTP 401 Unauthorized. The Open Cloud API key is invalid or does not have permission for this Roblox endpoint.".to_string());
        }
        if response.status().as_u16() == 403 {
            return Err("HTTP 403 Forbidden. Check the API key scope and the asset/endpoint access permissions.".to_string());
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
    api_key: &str,
) -> Result<Vec<u8>, String> {
    let cache_file = cache_dir.join(format!("{asset_id}.image"));
    if let Ok(bytes) = fs::read(&cache_file) {
        if !bytes.is_empty()
            && bytes.len() <= MAX_TEXTURE_BYTES
            && image::load_from_memory(&bytes).is_ok()
        {
            return Ok(bytes);
        }
    }

    // Roblox's unauthenticated Asset Delivery endpoints now return 401 for many assets.
    // Use the documented Open Cloud endpoint and API key instead of hammering legacy URLs.
    let metadata_url = format!("https://apis.roblox.com/asset-delivery-api/v1/assetId/{asset_id}");
    let metadata_response = request_with_rate_limit(client, &metadata_url, Some(api_key))?;
    let metadata: serde_json::Value = metadata_response.json()
        .map_err(|e| format!("invalid authenticated Asset Delivery JSON: {e}"))?;

    let mut locations = Vec::<String>::new();
    if let Some(location) = metadata.get("location").and_then(serde_json::Value::as_str) {
        locations.push(location.to_string());
    }
    if let Some(items) = metadata.get("locations").and_then(serde_json::Value::as_array) {
        for item in items {
            if let Some(location) = item.get("location").and_then(serde_json::Value::as_str)
                .or_else(|| item.as_str())
            {
                locations.push(location.to_string());
            }
        }
    }
    if locations.is_empty() {
        return Err("Authenticated Asset Delivery returned no download location. Verify this asset is accessible to the API key.".to_string());
    }

    let mut last_error = "Roblox returned no usable CDN location".to_string();
    for url in locations {
        if !url.starts_with("https://") {
            last_error = "Roblox returned a non-HTTPS download location".to_string();
            continue;
        }
        // The signed temporary CDN location is authorized by its URL; do not send the API key to a CDN host.
        let response = request_with_rate_limit(client, &url, None)?;
        let mut limited = response.take(MAX_TEXTURE_BYTES as u64 + 1);
        let mut bytes = Vec::new();
        limited.read_to_end(&mut bytes).map_err(|e| format!("CDN read failed: {e}"))?;
        if bytes.len() > MAX_TEXTURE_BYTES {
            last_error = "image exceeds 16 MB".to_string();
            continue;
        }
        if image::load_from_memory(&bytes).is_err() {
            last_error = "CDN response is not a supported image; asset may not be a raster image".to_string();
            continue;
        }
        fs::write(&cache_file, &bytes).map_err(|e| format!("cannot write texture cache: {e}"))?;
        return Ok(bytes);
    }
    Err(last_error)
}


fn roblox_cdn_url(hash: &str) -> String {
    let mut server = 31_u8;
    for byte in hash.as_bytes().iter().take(38) {
        server ^= *byte;
    }
    format!("https://t{}.rbxcdn.com/{}", server % 8, hash)
}

fn roblox_cdn_hash_bytes(
    client: &reqwest::blocking::Client,
    hash: &str,
    max_bytes: usize,
    label: &str,
) -> Result<Vec<u8>, String> {
    let preferred = roblox_cdn_url(hash);
    let preferred_server = preferred
        .strip_prefix("https://t")
        .and_then(|value| value.split('.').next())
        .and_then(|value| value.parse::<u8>().ok())
        .unwrap_or(0) % 8;
    let mut errors = Vec::new();

    // Avatar metadata occasionally points at a CDN shard that is not serving
    // this cached hash. Try the suggested shard first, then the remaining 7.
    for offset in 0..8u8 {
        let server = (preferred_server + offset) % 8;
        let url = format!("https://t{server}.rbxcdn.com/{hash}");
        match request_with_rate_limit(client, &url, None) {
            Ok(response) => match read_limited_content(response, max_bytes, label) {
                Ok(bytes) => return Ok(bytes),
                Err(error) => errors.push(error),
            },
            Err(error) => {
                if error.contains("HTTP 429") {
                    return Err(error);
                }
                errors.push(error);
            }
        }
    }

    Err(errors.into_iter().take(3).collect::<Vec<_>>().join(" | "))
}

fn read_limited_content(
    response: reqwest::blocking::Response,
    max_bytes: usize,
    label: &str,
) -> Result<Vec<u8>, String> {
    if !response.status().is_success() {
        return Err(format!("{label}: HTTP {}", response.status()));
    }
    let mut limited = response.take(max_bytes as u64 + 1);
    let mut bytes = Vec::new();
    limited.read_to_end(&mut bytes).map_err(|e| format!("{label}: read failed: {e}"))?;
    if bytes.len() > max_bytes {
        return Err(format!("{label}: file exceeds {} MB", max_bytes / 1024 / 1024));
    }
    Ok(bytes)
}

fn download_roblox_avatar(
    client: &reqwest::blocking::Client,
    username: &str,
    api_key: &str,
    texture_cache: &Path,
) -> Result<(GameAvatar, HashMap<String, Vec<u8>>), String> {
    let body = serde_json::json!({
        "usernames": [username.trim()],
        "excludeBannedUsers": true
    });
    let lookup = client
        .post("https://users.roblox.com/v1/usernames/users")
        .json(&body)
        .send()
        .map_err(|e| format!("Roblox username lookup failed: {e}"))?;
    let lookup_status = lookup.status();
    let lookup_json: serde_json::Value = lookup
        .json()
        .map_err(|e| format!("Roblox username lookup returned invalid JSON: {e}"))?;
    if !lookup_status.is_success() {
        return Err(format!("Roblox username lookup: HTTP {lookup_status}: {lookup_json}"));
    }
    let user = lookup_json
        .get("data")
        .and_then(serde_json::Value::as_array)
        .and_then(|items| items.first())
        .ok_or_else(|| format!("Roblox username '{}' was not found", username.trim()))?;
    let user_id = user.get("id").and_then(serde_json::Value::as_u64)
        .ok_or_else(|| "Roblox did not return a numeric user ID".to_string())?;
    let canonical_username = user.get("name").and_then(serde_json::Value::as_str)
        .unwrap_or(username.trim()).to_string();

    let endpoint = format!("https://thumbnails.roblox.com/v1/users/avatar-3d?userId={user_id}");
    let mut image_url = None;
    let mut last_state = "Unknown".to_string();
    for attempt in 0..10 {
        let response = request_with_rate_limit(client, &endpoint, Some(api_key))
            .map_err(|e| format!("3D avatar endpoint (requires Thumbnails: Read): {e}"))?;
        let data: serde_json::Value = response.json()
            .map_err(|e| format!("3D avatar endpoint returned invalid JSON: {e}"))?;
        last_state = data.get("state").and_then(serde_json::Value::as_str)
            .unwrap_or("Unknown").to_string();
        image_url = data.get("imageUrl").and_then(serde_json::Value::as_str).map(str::to_string);
        if image_url.is_some() {
            break;
        }
        if attempt < 9 {
            thread::sleep(Duration::from_millis(900));
        }
    }

    let image_url = image_url.ok_or_else(|| format!("Roblox did not prepare the 3D avatar (state: {last_state})"))?;
    if !image_url.starts_with("https://") {
        return Err("Roblox returned an unsafe avatar metadata URL".to_string());
    }
    let metadata_response = request_with_rate_limit(client, &image_url, None)?;
    let metadata: serde_json::Value = metadata_response.json()
        .map_err(|e| format!("3D avatar metadata is invalid: {e}"))?;
    let obj_hash = metadata.get("obj").and_then(serde_json::Value::as_str)
        .ok_or_else(|| "Roblox did not return an OBJ mesh hash".to_string())?;
    let mtl_hash = metadata.get("mtl").and_then(serde_json::Value::as_str)
        .ok_or_else(|| "Roblox did not return an MTL material hash".to_string())?;

    let obj_bytes = roblox_cdn_hash_bytes(client, obj_hash, 48 * 1024 * 1024, "avatar OBJ")?;
    let obj = String::from_utf8(obj_bytes)
        .map_err(|e| format!("avatar OBJ is not UTF-8: {e}"))?;

    let mtl_bytes = roblox_cdn_hash_bytes(client, mtl_hash, 4 * 1024 * 1024, "avatar MTL")?;
    let mtl = String::from_utf8_lossy(&mtl_bytes).to_string();

    let texture_hashes: Vec<String> = metadata.get("textures")
        .and_then(serde_json::Value::as_array)
        .map(|items| items.iter().filter_map(serde_json::Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();

    let mut textures = HashMap::new();
    for hash in texture_hashes.into_iter().take(32) {
        let cached = texture_cache.join(format!("avatar_{hash}.image"));
        let cached_bytes = fs::read(&cached)
            .ok()
            .filter(|bytes| image::load_from_memory(bytes).is_ok());

        let bytes = if let Some(bytes) = cached_bytes {
            Some(bytes)
        } else {
            match roblox_cdn_hash_bytes(client, &hash, MAX_TEXTURE_BYTES, "avatar texture") {
                Ok(bytes) if image::load_from_memory(&bytes).is_ok() => {
                    let _ = fs::write(&cached, &bytes);
                    Some(bytes)
                }
                Ok(_) => {
                    eprintln!("Avatar texture {hash} is not a supported image; continuing without this texture.");
                    None
                }
                Err(error) => {
                    eprintln!("Avatar texture {hash} could not be downloaded: {error}; continuing with the remaining avatar parts.");
                    None
                }
            }
        };

        if let Some(bytes) = bytes {
            textures.insert(hash, bytes);
        }
    }

    let read_aabb = |axis: &str, fallback: f32, side: &str| {
        metadata.get("aabb")
            .and_then(|aabb| aabb.get(side))
            .and_then(|point| point.get(axis))
            .and_then(serde_json::Value::as_f64)
            .map(|value| value as f32)
            .unwrap_or(fallback)
    };

    let avatar = GameAvatar {
        username: canonical_username,
        user_id,
        obj,
        mtl,
        bounds_min: [
            read_aabb("x", -1.0, "min"),
            read_aabb("y", 0.0, "min"),
            read_aabb("z", -1.0, "min"),
        ],
        bounds_max: [
            read_aabb("x", 1.0, "max"),
            read_aabb("y", 6.0, "max"),
            read_aabb("z", 1.0, "max"),
        ],
    };

    Ok((avatar, textures))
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
    let input_canonical = fs::canonicalize(&input).ok();
    let runtime_canonical = fs::canonicalize(&runtime).ok();
    let output_canonical = fs::canonicalize(&output).ok();
    if output_canonical.is_some() && (output_canonical == runtime_canonical || output_canonical == input_canonical) {
        return Err("Output path must not overwrite the runtime executable or source place/model.".to_string());
    }

    let api_key = env::var("RE_ASSET_API_KEY").ok();
    let avatar_username = env::var("RE_ROBLOX_USERNAME").ok();
    println!("RealEngine Compiler 0.4");
    println!("Importing: {}", input.display());
    let package = build_package(&input, api_key.as_deref(), avatar_username.as_deref())?;
    println!("Scene: {} objects, {} GUI elements, {} Luau scripts, {} textures embedded, avatar: {}.",
        package.objects.len(),
        package.gui.len(),
        package.scripts.len(),
        package.embedded_textures.len(),
        package.avatar.as_ref().map(|avatar| avatar.username.as_str()).unwrap_or("fallback"));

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
