use bevy::{
    input::mouse::{MouseMotion, MouseWheel},
    math::EulerRot,
    prelude::*,
    window::PrimaryWindow,
};
use bevy_egui::{egui, EguiContexts, EguiPlugin};
use bevy::render::mesh::Indices;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{
    Extent3d, PrimitiveTopology, TextureDimension, TextureFormat,
};
use mlua::{Lua, MultiValue, Value};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, File},
    io::{BufReader, Read},
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, Receiver},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use rbx_dom_weak::{types::Variant, ustr, WeakDom};

fn main() {
    App::new()
        .insert_resource(ClearColor(Color::srgb(0.075, 0.09, 0.12)))
        .insert_resource(AmbientLight {
            color: Color::WHITE,
            brightness: 230.0,
        })
        .init_resource::<EditorState>()
        .init_resource::<OrbitCamera>()
        .init_resource::<DragState>()
        .init_resource::<ScriptWorkspace>()
        .init_resource::<TextureImportState>()
        .init_resource::<PlayerRuntime>()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "RealEngine Studio".to_string(),
                resolution: (1600.0_f32, 960.0_f32).into(),
                resizable: true,
                ..default()
            }),
            ..default()
        }))
        .add_plugins(EguiPlugin)
        .add_systems(Startup, setup_scene)
        .add_systems(
            Update,
            (
                camera_controls,
                viewport_interaction,
                editor_ui,
                apply_texture_downloads,
                apply_avatar_download,
                player_controller,
                animate_fallback_avatar,
                simulate_scene,
                draw_selection,
            )
                .chain(),
        )
        .run();
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
enum ObjectKind {
    Block,
    Sphere,
    Cylinder,
}

impl ObjectKind {
    fn label(self) -> &'static str {
        match self {
            Self::Block => "Блок",
            Self::Sphere => "Сфера",
            Self::Cylinder => "Цилиндр",
        }
    }

    fn default_color(self) -> [f32; 4] {
        match self {
            Self::Block => [0.24, 0.55, 0.90, 1.0],
            Self::Sphere => [0.30, 0.78, 0.54, 1.0],
            Self::Cylinder => [0.92, 0.57, 0.25, 1.0],
        }
    }

    fn half_extents(self) -> Vec3 {
        match self {
            Self::Block | Self::Sphere | Self::Cylinder => Vec3::ONE,
        }
    }
}

#[derive(Component, Clone)]
struct EditorObject {
    id: u32,
    kind: ObjectKind,
    color: [f32; 4],
    anchored: bool,
    velocity: Vec3,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum LimbRole {
    Torso,
    Head,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
}

#[derive(Component, Clone, Copy)]
struct CharacterLimb {
    role: LimbRole,
    base_rotation: Quat,
}

#[derive(Component)]
struct EditorCamera;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TransformTool {
    Select,
    Move,
    Rotate,
    Scale,
}

impl TransformTool {
    fn title(self) -> &'static str {
        match self {
            Self::Select => "Выбор",
            Self::Move => "Перемещение",
            Self::Rotate => "Вращение",
            Self::Scale => "Масштаб",
        }
    }
}

#[derive(Resource)]
struct EditorState {
    selected: Option<Entity>,
    next_id: u32,
    playing: bool,
    project_name: String,
    project_path: String,
    status: String,
    tool: TransformTool,
    snap_enabled: bool,
    script_panel_open: bool,
    play_dialog_open: bool,
    roblox_username: String,
    roblox_api_key: String,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            selected: None,
            next_id: 1,
            playing: false,
            project_name: "Мой первый проект".to_string(),
            project_path: "MyFirstProject.realproj".to_string(),
            status: "Готово".to_string(),
            tool: TransformTool::Select,
            snap_enabled: true,
            script_panel_open: false,
            play_dialog_open: false,
            roblox_username: String::new(),
            roblox_api_key: String::new(),
        }
    }
}

#[derive(Resource)]
struct OrbitCamera {
    focus: Vec3,
    yaw: f32,
    pitch: f32,
    distance: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            focus: Vec3::new(0.0, 1.0, 0.0),
            yaw: 0.72,
            pitch: 0.38,
            distance: 23.0,
        }
    }
}

#[derive(Resource, Default)]
struct DragState {
    active: bool,
    entity: Option<Entity>,
    start_cursor: Vec2,
    start_transform: Transform,
    grab_offset: Vec3,
    plane_y: f32,
}


#[derive(Component)]
struct PlayerController;

#[derive(Component)]
struct FallbackAvatarPart;

#[derive(Component)]
struct PlayerVisual;

#[derive(Resource, Default)]
struct PlayerRuntime {
    receiver: Option<Mutex<Receiver<Result<DownloadedRobloxAvatar, String>>>>,
    root: Option<Entity>,
    visual: Option<Entity>,
    velocity: Vec3,
    grounded: bool,
    walk_phase: f32,
    moving: bool,
    avatar_username: String,
}

struct DownloadedRobloxAvatar {
    username: String,
    user_id: u64,
    obj: String,
    mtl: String,
    textures: HashMap<String, Vec<u8>>,
    bounds_min: Vec3,
    bounds_max: Vec3,
}

#[derive(Default)]
struct ObjMeshGroup {
    material_name: String,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

#[derive(Default, Clone)]
struct ObjMaterialInfo {
    diffuse: [f32; 3],
    texture_hash: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct ScriptDocument {
    name: String,
    source: String,
}

#[derive(Resource, Default)]
struct ScriptWorkspace {
    documents: Vec<ScriptDocument>,
    selected: Option<usize>,
    output: Vec<String>,
}

enum ScriptCommand {
    SpawnBlock(Vec3),
    SetPosition(u32, Vec3),
    SetColor(u32, [f32; 4]),
    SetAnchored(u32, bool),
}

#[derive(Serialize, Deserialize)]
struct ProjectFile {
    format_version: u32,
    name: String,
    objects: Vec<SavedObject>,
    #[serde(default)]
    scripts: Vec<ScriptDocument>,
}

#[derive(Serialize, Deserialize)]
struct SavedObject {
    id: u32,
    name: String,
    kind: ObjectKind,
    position: [f32; 3],
    rotation: [f32; 4],
    scale: [f32; 3],
    color: [f32; 4],
    anchored: bool,
    #[serde(default)]
    character_role: Option<LimbRole>,
}


#[derive(Default)]
struct ImportedPlace {
    parts: Vec<ImportedPart>,
    scripts: Vec<ScriptDocument>,
    mesh_proxies: usize,
    ignored_instances: usize,
}

struct ImportedFaceTexture {
    asset_id: String,
    face: u32,
}

struct ImportedPart {
    name: String,
    kind: ObjectKind,
    position: Vec3,
    rotation: Quat,
    scale: Vec3,
    color: [f32; 4],
    anchored: bool,
    texture_id: Option<String>,
    face_textures: Vec<ImportedFaceTexture>,
}

#[derive(Resource, Default)]
struct TextureImportState {
    receiver: Option<Mutex<Receiver<TextureDownloadEvent>>>,
    material_bindings: HashMap<String, Vec<Handle<StandardMaterial>>>,
    expected: usize,
    loaded: usize,
    failed: usize,
    attempted: usize,
    recent_errors: VecDeque<String>,
}

enum TextureDownloadEvent {
    RequestStarted { asset_id: String, endpoint: String },
    Finished(TextureDownloadResult),
}

struct TextureDownloadResult {
    asset_id: String,
    decoded: Result<DecodedTexture, String>,
}

struct DecodedTexture {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

fn read_vector3(instance: &rbx_dom_weak::Instance, property: &str) -> Option<Vec3> {
    match instance.properties.get(&ustr(property)) {
        Some(Variant::Vector3(value)) => Some(Vec3::new(value.x, value.y, value.z)),
        _ => None,
    }
}

fn read_color(instance: &rbx_dom_weak::Instance) -> [f32; 4] {
    match instance.properties.get(&ustr("Color")) {
        Some(Variant::Color3(value)) => [value.r, value.g, value.b, 1.0],
        Some(Variant::Color3uint8(value)) => [
            value.r as f32 / 255.0,
            value.g as f32 / 255.0,
            value.b as f32 / 255.0,
            1.0,
        ],
        _ => [0.64, 0.64, 0.68, 1.0],
    }
}


fn normalise_roblox_asset_id(content: &str) -> Option<String> {
    let value = content.trim();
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
        .take_while(|character| character.is_ascii_digit())
        .collect();

    if digits.is_empty() || digits.parse::<u64>().unwrap_or(0) == 0 {
        None
    } else {
        Some(digits)
    }
}

fn read_asset_id(instance: &rbx_dom_weak::Instance, property: &str) -> Option<String> {
    let content = match instance.properties.get(&ustr(property)) {
        Some(Variant::ContentId(value)) => value.as_str().to_string(),
        Some(Variant::Content(value)) => value.as_uri()?.to_string(),
        Some(Variant::String(value)) => value.clone(),
        _ => return None,
    };
    normalise_roblox_asset_id(&content)
}

fn read_face_index(instance: &rbx_dom_weak::Instance) -> u32 {
    match instance.properties.get(&ustr("Face")) {
        Some(Variant::EnumItem(value)) => value.value,
        Some(Variant::Enum(value)) => value.to_u32(),
        Some(Variant::Int32(value)) => (*value).max(0) as u32,
        _ => 0, // NormalId.Top
    }
}

fn roblox_texture_cache_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache"))
        })
        .unwrap_or_else(std::env::temp_dir);

    base.join("RealEngine")
        .join("Cache")
        .join("RobloxTextures")
}

const MAX_ROBLOX_ASSET_BYTES: usize = 24 * 1024 * 1024;

fn read_limited_response(
    response: reqwest::blocking::Response,
    asset_id: &str,
) -> Result<Vec<u8>, String> {
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }

    let mut limited = response.take(MAX_ROBLOX_ASSET_BYTES as u64 + 1);
    let mut bytes = Vec::new();
    limited
        .read_to_end(&mut bytes)
        .map_err(|error| format!("ошибка чтения ответа: {error}"))?;

    if bytes.len() > MAX_ROBLOX_ASSET_BYTES {
        return Err(String::from("ответ больше 24 МБ"));
    }
    image::load_from_memory(&bytes)
        .map_err(|error| format!("ответ не является изображением: {error}"))?;
    let _ = asset_id;
    Ok(bytes)
}

fn send_texture_request_event(
    sender: &mpsc::Sender<TextureDownloadEvent>,
    asset_id: &str,
    endpoint: &str,
) {
    let _ = sender.send(TextureDownloadEvent::RequestStarted {
        asset_id: asset_id.to_string(),
        endpoint: endpoint.to_string(),
    });
}

fn fetch_roblox_asset_bytes(
    client: &reqwest::blocking::Client,
    asset_id: &str,
    cache_dir: &Path,
    sender: &mpsc::Sender<TextureDownloadEvent>,
) -> Result<Vec<u8>, String> {
    let cache_file = cache_dir.join(format!("{asset_id}.asset"));
    if let Ok(bytes) = fs::read(&cache_file) {
        if !bytes.is_empty()
            && bytes.len() <= MAX_ROBLOX_ASSET_BYTES
            && image::load_from_memory(&bytes).is_ok()
        {
            return Ok(bytes);
        }
    }

    fs::create_dir_all(cache_dir)
        .map_err(|error| format!("не удалось создать кэш: {error}"))?;

    // Current Asset Delivery API returns temporary CDN URLs in JSON.
    // The CDN URL is then requested separately for the actual image bytes.
    let metadata_url = format!("https://assetdelivery.roblox.com/v2/assetId/{asset_id}");
    send_texture_request_event(sender, asset_id, &metadata_url);
    let mut errors = Vec::new();

    match client
        .get(&metadata_url)
        .header("Accept", "application/json")
        .send()
    {
        Ok(response) if response.status().is_success() => {
            let status = response.status();
            match response.text() {
                Ok(body) => match serde_json::from_str::<serde_json::Value>(&body) {
                    Ok(json) => {
                        let locations = json
                            .get("locations")
                            .and_then(serde_json::Value::as_array)
                            .cloned()
                            .unwrap_or_default();

                        if locations.is_empty() {
                            errors.push(format!("Asset Delivery v2: HTTP {status}, нет locations"));
                        }

                        for location in locations {
                            let cdn_url = location
                                .get("location")
                                .and_then(serde_json::Value::as_str)
                                .or_else(|| location.as_str());

                            let Some(cdn_url) = cdn_url else {
                                continue;
                            };
                            if !cdn_url.starts_with("https://") {
                                errors.push(String::from("Roblox вернул небезопасный CDN URL"));
                                continue;
                            }

                            send_texture_request_event(sender, asset_id, cdn_url);
                            match client.get(cdn_url).send() {
                                Ok(response) => match read_limited_response(response, asset_id) {
                                    Ok(bytes) => {
                                        let _ = fs::write(&cache_file, &bytes);
                                        return Ok(bytes);
                                    }
                                    Err(error) => errors.push(format!("CDN: {error}")),
                                },
                                Err(error) => errors.push(format!("ошибка CDN-соединения: {error}")),
                            }
                        }
                    }
                    Err(error) => errors.push(format!("Asset Delivery v2 вернул некорректный JSON: {error}")),
                },
                Err(error) => errors.push(format!("не удалось прочитать Asset Delivery v2: {error}")),
            }
        }
        Ok(response) => errors.push(format!("Asset Delivery v2: HTTP {}", response.status())),
        Err(error) => errors.push(format!("Asset Delivery v2 connection: {error}")),
    }

    // Compatibility fallback: legacy endpoints return or redirect to the
    // asset bytes directly. Keep these after the documented v2 route.
    let legacy_endpoints = [
        format!("https://assetdelivery.roblox.com/v1/asset/?id={asset_id}"),
        format!("https://assetdelivery.roblox.com/v1/assetId/{asset_id}"),
        format!("https://www.roblox.com/asset/?id={asset_id}"),
    ];

    for url in legacy_endpoints {
        send_texture_request_event(sender, asset_id, &url);
        match client.get(&url).send() {
            Ok(response) => match read_limited_response(response, asset_id) {
                Ok(bytes) => {
                    let _ = fs::write(&cache_file, &bytes);
                    return Ok(bytes);
                }
                Err(error) => errors.push(format!("{}: {error}", url)),
            },
            Err(error) => errors.push(format!("{}: {error}", url)),
        }
    }

    let detail = errors
        .into_iter()
        .take(3)
        .collect::<Vec<_>>()
        .join(" | ");
    Err(if detail.is_empty() {
        String::from("Roblox не вернул изображение")
    } else {
        detail
    })
}

fn start_texture_downloads(asset_ids: Vec<String>) -> Receiver<TextureDownloadEvent> {
    let (sender, receiver) = mpsc::channel::<TextureDownloadEvent>();
    let queue = Arc::new(Mutex::new(VecDeque::from(asset_ids)));
    let cache_dir = roblox_texture_cache_dir();
    let worker_count = queue
        .lock()
        .map(|items| items.len().min(4))
        .unwrap_or(0);

    for _ in 0..worker_count {
        let sender = sender.clone();
        let queue = Arc::clone(&queue);
        let cache_dir = cache_dir.clone();

        thread::spawn(move || {
            // Report thread startup before building the HTTP client. If the
            // client cannot initialise, the UI now shows the actual reason
            // instead of silently reporting 0 downloaded images.
            let client = reqwest::blocking::Client::builder()
                .connect_timeout(Duration::from_secs(8))
                .timeout(Duration::from_secs(25))
                .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) RealEngineStudio/0.4")
                .build();

            let client = match client {
                Ok(client) => client,
                Err(error) => {
                    if let Ok(mut items) = queue.lock() {
                        while let Some(asset_id) = items.pop_front() {
                            let _ = sender.send(TextureDownloadEvent::Finished(TextureDownloadResult {
                                asset_id,
                                decoded: Err(format!("HTTP client initialization failed: {error}")),
                            }));
                        }
                    }
                    return;
                }
            };

            loop {
                let next_id = match queue.lock() {
                    Ok(mut items) => items.pop_front(),
                    Err(_) => None,
                };
                let Some(asset_id) = next_id else {
                    break;
                };

                let decoded = fetch_roblox_asset_bytes(&client, &asset_id, &cache_dir, &sender)
                    .and_then(|bytes| {
                        let decoded = image::load_from_memory(&bytes)
                            .map_err(|error| format!("не удалось декодировать изображение: {error}"))?;
                        // Original bytes remain in disk cache; preview GPU image is capped at 2048px.
                        let rgba = decoded.thumbnail(2048, 2048).to_rgba8();
                        Ok(DecodedTexture {
                            width: rgba.width(),
                            height: rgba.height(),
                            rgba: rgba.into_raw(),
                        })
                    });

                if sender
                    .send(TextureDownloadEvent::Finished(TextureDownloadResult {
                        asset_id,
                        decoded,
                    }))
                    .is_err()
                {
                    break;
                }
            }
        });
    }

    drop(sender);
    receiver
}

fn register_texture_binding(
    state: &mut TextureImportState,
    asset_id: &str,
    material: &Handle<StandardMaterial>,
) {
    let handles = state.material_bindings.entry(asset_id.to_string()).or_default();
    if !handles.contains(material) {
        handles.push(material.clone());
    }
}

fn decal_face_transform(face: u32) -> Transform {
    let (translation, rotation) = match face {
        1 => (
            Vec3::new(0.0, -1.006, 0.0),
            Quat::from_rotation_x(std::f32::consts::PI),
        ), // Bottom
        2 => (
            Vec3::new(0.0, 0.0, 1.006),
            Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
        ), // Back
        3 => (
            Vec3::new(0.0, 0.0, -1.006),
            Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
        ), // Front
        4 => (
            Vec3::new(1.006, 0.0, 0.0),
            Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2),
        ), // Right
        5 => (
            Vec3::new(-1.006, 0.0, 0.0),
            Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        ), // Left
        _ => (Vec3::new(0.0, 1.006, 0.0), Quat::IDENTITY), // Top
    };

    Transform {
        translation,
        rotation,
        scale: Vec3::splat(1.002),
    }
}

fn apply_texture_downloads(
    mut importer: ResMut<TextureImportState>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut state: ResMut<EditorState>,
) {
    let mut events = Vec::with_capacity(32);
    if let Some(receiver) = importer.receiver.as_ref() {
        if let Ok(receiver) = receiver.lock() {
            for _ in 0..32 {
                match receiver.try_recv() {
                    Ok(event) => events.push(event),
                    Err(mpsc::TryRecvError::Empty)
                    | Err(mpsc::TryRecvError::Disconnected) => break,
                }
            }
        }
    }

    let had_updates = !events.is_empty();
    for event in events {
        match event {
            TextureDownloadEvent::RequestStarted { asset_id, endpoint } => {
                importer.attempted += 1;
                state.status = format!(
                    "Текстуры Roblox: запрос {} / {} — {} ({})",
                    importer.attempted,
                    importer.expected,
                    asset_id,
                    endpoint
                );
            }
            TextureDownloadEvent::Finished(result) => {
                match result.decoded {
                    Ok(decoded) => {
                        let texture = images.add(Image::new(
                            Extent3d {
                                width: decoded.width,
                                height: decoded.height,
                                depth_or_array_layers: 1,
                            },
                            TextureDimension::D2,
                            decoded.rgba,
                            TextureFormat::Rgba8UnormSrgb,
                            default(),
                        ));

                        if let Some(handles) = importer.material_bindings.get(&result.asset_id) {
                            for handle in handles {
                                if let Some(material) = materials.get_mut(handle) {
                                    material.base_color_texture = Some(texture.clone());
                                }
                            }
                        }
                        importer.loaded += 1;
                    }
                    Err(error) => {
                        importer.failed += 1;
                        if importer.recent_errors.len() >= 3 {
                            importer.recent_errors.pop_front();
                        }
                        importer.recent_errors.push_back(format!(
                            "{}: {}",
                            result.asset_id,
                            error.chars().take(180).collect::<String>()
                        ));
                    }
                }
            }
        }
    }

    if importer.expected > 0 && importer.loaded + importer.failed >= importer.expected {
        importer.receiver = None;
        let error_detail = importer
            .recent_errors
            .front()
            .map(|error| format!(" Первая ошибка: {error}"))
            .unwrap_or_default();
        state.status = format!(
            "Текстуры Roblox: {}/{} загружено; запросов: {}; ошибок: {}.{}",
            importer.loaded,
            importer.expected,
            importer.attempted,
            importer.failed,
            error_detail
        );
    } else if importer.expected > 0 && had_updates {
        state.status = format!(
            "Текстуры Roblox: запросов {}, готово {}/{}",
            importer.attempted,
            importer.loaded + importer.failed,
            importer.expected
        );
    }
}


fn avatar_api_error(status: reqwest::StatusCode, body: &str) -> String {
    format!(
        "Roblox API вернул HTTP {}: {}",
        status,
        body.chars().take(220).collect::<String>()
    )
}

fn download_limited_bytes(
    response: reqwest::blocking::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let mut limited = response.take(max_bytes as u64 + 1);
    let mut bytes = Vec::new();
    limited
        .read_to_end(&mut bytes)
        .map_err(|error| format!("ошибка чтения ответа: {error}"))?;
    if bytes.len() > max_bytes {
        return Err(format!("файл превышает лимит {} МБ", max_bytes / 1024 / 1024));
    }
    Ok(bytes)
}

fn roblox_cdn_url(hash: &str) -> String {
    let mut server = 31_u8;
    for byte in hash.as_bytes().iter().take(38) {
        server ^= *byte;
    }
    format!("https://t{}.rbxcdn.com/{}", server % 8, hash)
}

fn start_roblox_avatar_download(
    username: String,
    api_key: String,
) -> Receiver<Result<DownloadedRobloxAvatar, String>> {
    let (sender, receiver) = mpsc::channel();

    thread::spawn(move || {
        let result = (|| -> Result<DownloadedRobloxAvatar, String> {
            let client = reqwest::blocking::Client::builder()
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(45))
                .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) RealEngineStudio/0.5")
                .build()
                .map_err(|error| format!("Не удалось создать HTTP-клиент: {error}"))?;

            // Resolve the exact account username first; display names are not unique.
            let lookup_body = serde_json::json!({
                "usernames": [username.trim()],
                "excludeBannedUsers": true
            });
            let lookup_response = client
                .post("https://users.roblox.com/v1/usernames/users")
                .header("Content-Type", "application/json")
                .body(lookup_body.to_string())
                .send()
                .map_err(|error| format!("Не удалось найти Roblox-пользователя: {error}"))?;

            let lookup_status = lookup_response.status();
            let lookup_text = lookup_response
                .text()
                .map_err(|error| format!("Не удалось прочитать ответ поиска пользователя: {error}"))?;
            if !lookup_status.is_success() {
                return Err(avatar_api_error(lookup_status, &lookup_text));
            }

            let lookup_json: serde_json::Value = serde_json::from_str(&lookup_text)
                .map_err(|error| format!("Некорректный ответ поиска пользователя: {error}"))?;
            let user = lookup_json
                .get("data")
                .and_then(serde_json::Value::as_array)
                .and_then(|items| items.first())
                .ok_or_else(|| format!("Roblox-пользователь '{}' не найден", username.trim()))?;
            let user_id = user
                .get("id")
                .and_then(serde_json::Value::as_u64)
                .ok_or_else(|| String::from("Roblox не вернул числовой User ID"))?;
            let canonical_username = user
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(username.trim())
                .to_string();

            // Roblox requires an Open Cloud key with thumbnails:read for avatar-3d.
            let thumbnail_url = format!(
                "https://thumbnails.roblox.com/v1/users/avatar-3d?userId={}",
                user_id
            );
            let mut image_url = None;
            let mut last_state = String::new();

            for attempt in 0..8 {
                let response = client
                    .get(&thumbnail_url)
                    .header("x-api-key", api_key.trim())
                    .send()
                    .map_err(|error| format!("Не удалось запросить 3D-аватар: {error}"))?;
                let status = response.status();
                let body = response
                    .text()
                    .map_err(|error| format!("Не удалось прочитать ответ Avatar 3D: {error}"))?;
                if !status.is_success() {
                    return Err(avatar_api_error(status, &body));
                }

                let json: serde_json::Value = serde_json::from_str(&body)
                    .map_err(|error| format!("Некорректный ответ Avatar 3D: {error}"))?;
                last_state = json
                    .get("state")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("Unknown")
                    .to_string();
                image_url = json
                    .get("imageUrl")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string);

                if image_url.is_some() {
                    break;
                }
                if attempt < 7 {
                    thread::sleep(Duration::from_millis(900));
                }
            }

            let image_url = image_url.ok_or_else(|| {
                format!("Roblox пока не подготовил 3D-аватар (state: {last_state})")
            })?;
            if !image_url.starts_with("https://") {
                return Err(String::from("Roblox вернул недопустимый URL модели"));
            }

            let metadata_response = client
                .get(&image_url)
                .send()
                .map_err(|error| format!("Не удалось получить метаданные модели: {error}"))?;
            let metadata_status = metadata_response.status();
            let metadata_text = metadata_response
                .text()
                .map_err(|error| format!("Не удалось прочитать метаданные модели: {error}"))?;
            if !metadata_status.is_success() {
                return Err(avatar_api_error(metadata_status, &metadata_text));
            }
            let metadata: serde_json::Value = serde_json::from_str(&metadata_text)
                .map_err(|error| format!("Некорректные метаданные 3D-аватара: {error}"))?;

            let obj_hash = metadata
                .get("obj")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| String::from("Roblox не вернул OBJ-модель"))?;
            let mtl_hash = metadata
                .get("mtl")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| String::from("Roblox не вернул MTL-материалы"))?;

            let obj_response = client
                .get(roblox_cdn_url(obj_hash))
                .send()
                .map_err(|error| format!("Не удалось скачать OBJ-модель: {error}"))?;
            let obj_bytes = download_limited_bytes(obj_response, 48 * 1024 * 1024)?;
            let obj = String::from_utf8(obj_bytes)
                .map_err(|error| format!("Roblox OBJ не является UTF-8: {error}"))?;

            let mtl_response = client
                .get(roblox_cdn_url(mtl_hash))
                .send()
                .map_err(|error| format!("Не удалось скачать MTL-материалы: {error}"))?;
            let mtl_bytes = download_limited_bytes(mtl_response, 4 * 1024 * 1024)?;
            let mtl = String::from_utf8_lossy(&mtl_bytes).to_string();

            let texture_hashes: Vec<String> = metadata
                .get("textures")
                .and_then(serde_json::Value::as_array)
                .map(|items| {
                    items.iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();

            let mut textures = HashMap::new();
            for hash in texture_hashes.into_iter().take(32) {
                let texture_url = roblox_cdn_url(&hash);
                let response = client
                    .get(&texture_url)
                    .send()
                    .map_err(|error| format!("Не удалось скачать текстуру {hash}: {error}"))?;
                let bytes = download_limited_bytes(response, MAX_ROBLOX_ASSET_BYTES)?;
                if image::load_from_memory(&bytes).is_ok() {
                    textures.insert(hash, bytes);
                }
            }

            let bounds_min = metadata
                .get("aabb")
                .and_then(|aabb| aabb.get("min"))
                .map(|v| Vec3::new(
                    v.get("x").and_then(serde_json::Value::as_f64).unwrap_or(0.0) as f32,
                    v.get("y").and_then(serde_json::Value::as_f64).unwrap_or(0.0) as f32,
                    v.get("z").and_then(serde_json::Value::as_f64).unwrap_or(0.0) as f32,
                ))
                .unwrap_or(Vec3::new(-1.0, 0.0, -1.0));
            let bounds_max = metadata
                .get("aabb")
                .and_then(|aabb| aabb.get("max"))
                .map(|v| Vec3::new(
                    v.get("x").and_then(serde_json::Value::as_f64).unwrap_or(1.0) as f32,
                    v.get("y").and_then(serde_json::Value::as_f64).unwrap_or(6.0) as f32,
                    v.get("z").and_then(serde_json::Value::as_f64).unwrap_or(1.0) as f32,
                ))
                .unwrap_or(Vec3::new(1.0, 6.0, 1.0));

            Ok(DownloadedRobloxAvatar {
                username: canonical_username,
                user_id,
                obj,
                mtl,
                textures,
                bounds_min,
                bounds_max,
            })
        })();

        let _ = sender.send(result);
    });

    receiver
}

fn obj_index(raw: &str, count: usize) -> Option<usize> {
    let value = raw.parse::<i64>().ok()?;
    if value > 0 {
        usize::try_from(value - 1).ok().filter(|index| *index < count)
    } else if value < 0 {
        let index = count as i64 + value;
        usize::try_from(index).ok().filter(|index| *index < count)
    } else {
        None
    }
}

fn parse_obj_groups(
    text: &str,
    bounds_min: Vec3,
    bounds_max: Vec3,
) -> Vec<ObjMeshGroup> {
    let mut source_positions = Vec::<Vec3>::new();
    let mut source_normals = Vec::<Vec3>::new();
    let mut source_uvs = Vec::<Vec2>::new();
    let mut groups = Vec::<ObjMeshGroup>::new();
    let mut group_indices = HashMap::<String, usize>::new();
    let mut current_material = String::from("default");

    let bounds_height = (bounds_max.y - bounds_min.y).abs().max(0.01);
    let scale = 5.4 / bounds_height;
    let center_x = (bounds_min.x + bounds_max.x) * 0.5;
    let center_z = (bounds_min.z + bounds_max.z) * 0.5;

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_whitespace();
        match fields.next().unwrap_or("") {
            "v" => {
                let values: Vec<f32> = fields.filter_map(|value| value.parse().ok()).collect();
                if values.len() >= 3 {
                    source_positions.push(Vec3::new(values[0], values[1], values[2]));
                }
            }
            "vn" => {
                let values: Vec<f32> = fields.filter_map(|value| value.parse().ok()).collect();
                if values.len() >= 3 {
                    source_normals.push(Vec3::new(values[0], values[1], values[2]));
                }
            }
            "vt" => {
                let values: Vec<f32> = fields.filter_map(|value| value.parse().ok()).collect();
                if values.len() >= 2 {
                    source_uvs.push(Vec2::new(values[0], 1.0 - values[1]));
                }
            }
            "usemtl" => {
                current_material = fields.next().unwrap_or("default").to_string();
            }
            "f" => {
                let face: Vec<(usize, Option<usize>, Option<usize>)> = fields
                    .filter_map(|vertex| {
                        let mut parts = vertex.split('/');
                        let position = obj_index(parts.next().unwrap_or(""), source_positions.len())?;
                        let uv = parts.next().and_then(|value| {
                            if value.is_empty() { None } else { obj_index(value, source_uvs.len()) }
                        });
                        let normal = parts.next().and_then(|value| {
                            if value.is_empty() { None } else { obj_index(value, source_normals.len()) }
                        });
                        Some((position, uv, normal))
                    })
                    .collect();

                if face.len() < 3 {
                    continue;
                }

                let group_index = *group_indices.entry(current_material.clone()).or_insert_with(|| {
                    groups.push(ObjMeshGroup {
                        material_name: current_material.clone(),
                        ..default()
                    });
                    groups.len() - 1
                });

                for triangle_index in 1..face.len() - 1 {
                    let triangle = [face[0], face[triangle_index], face[triangle_index + 1]];
                    let p0 = source_positions[triangle[0].0];
                    let p1 = source_positions[triangle[1].0];
                    let p2 = source_positions[triangle[2].0];
                    let face_normal = (p1 - p0).cross(p2 - p0).normalize_or_zero();

                    let group = &mut groups[group_index];
                    for (position_index, uv_index, normal_index) in triangle {
                        let position = source_positions[position_index];
                        let local = Vec3::new(
                            (position.x - center_x) * scale,
                            (position.y - bounds_min.y) * scale,
                            (position.z - center_z) * scale,
                        );
                        group.positions.push(local.to_array());
                        let normal = normal_index
                            .and_then(|index| source_normals.get(index).copied())
                            .unwrap_or(face_normal)
                            .normalize_or_zero();
                        group.normals.push(normal.to_array());
                        group.uvs.push(
                            uv_index
                                .and_then(|index| source_uvs.get(index).copied())
                                .unwrap_or(Vec2::ZERO)
                                .to_array(),
                        );
                        group.indices.push(group.indices.len() as u32);
                    }
                }
            }
            _ => {}
        }
    }

    groups.retain(|group| !group.positions.is_empty());
    groups
}

fn parse_obj_materials(mtl: &str) -> HashMap<String, ObjMaterialInfo> {
    let mut materials = HashMap::new();
    let mut current = String::new();

    for line in mtl.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_whitespace();
        match fields.next().unwrap_or("") {
            "newmtl" => {
                current = fields.next().unwrap_or("default").to_string();
                materials.entry(current.clone()).or_insert(ObjMaterialInfo {
                    diffuse: [1.0, 1.0, 1.0],
                    texture_hash: None,
                });
            }
            "Kd" => {
                if let Some(material) = materials.get_mut(&current) {
                    let values: Vec<f32> = fields.filter_map(|value| value.parse().ok()).collect();
                    if values.len() >= 3 {
                        material.diffuse = [values[0], values[1], values[2]];
                    }
                }
            }
            "map_Kd" => {
                if let Some(material) = materials.get_mut(&current) {
                    let file = fields.last().unwrap_or("");
                    material.texture_hash = Some(
                        file.rsplit('/').next().unwrap_or(file).trim_matches('"').to_string()
                    );
                }
            }
            _ => {}
        }
    }

    materials
}

fn material_texture_bytes<'a>(
    material: &ObjMaterialInfo,
    textures: &'a HashMap<String, Vec<u8>>,
) -> Option<&'a Vec<u8>> {
    if let Some(reference) = material.texture_hash.as_deref() {
        let reference = reference.trim_end_matches(".png")
            .trim_end_matches(".jpg")
            .trim_end_matches(".jpeg");
        if let Some((_, bytes)) = textures.iter().find(|(hash, _)| {
            *hash == reference
                || hash.ends_with(reference)
                || reference.ends_with((*hash).as_str())
        }) {
            return Some(bytes);
        }
    }
    textures.values().next()
}

fn spawn_downloaded_avatar(
    commands: &mut Commands,
    root: Entity,
    avatar: &DownloadedRobloxAvatar,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> Result<usize, String> {
    let groups = parse_obj_groups(&avatar.obj, avatar.bounds_min, avatar.bounds_max);
    if groups.is_empty() {
        return Err(String::from("OBJ Roblox-аватара не содержит треугольников"));
    }

    let material_info = parse_obj_materials(&avatar.mtl);
    let mut image_cache = HashMap::<String, Handle<Image>>::new();

    for group in &groups {
        let info = material_info.get(&group.material_name).cloned().unwrap_or_default();
        let texture_handle = material_texture_bytes(&info, &avatar.textures)
            .and_then(|bytes| {
                let key = format!("{:x}", bytes.len()) + &group.material_name;
                if let Some(handle) = image_cache.get(&key) {
                    return Some(handle.clone());
                }
                let decoded = image::load_from_memory(bytes).ok()?;
                let rgba = decoded.thumbnail(2048, 2048).to_rgba8();
                let image = images.add(Image::new(
                    Extent3d {
                        width: rgba.width(),
                        height: rgba.height(),
                        depth_or_array_layers: 1,
                    },
                    TextureDimension::D2,
                    rgba.into_raw(),
                    TextureFormat::Rgba8UnormSrgb,
                    default(),
                ));
                image_cache.insert(key, image.clone());
                Some(image)
            });

        let material = materials.add(StandardMaterial {
            base_color: Color::srgb(
                info.diffuse[0].clamp(0.0, 1.0),
                info.diffuse[1].clamp(0.0, 1.0),
                info.diffuse[2].clamp(0.0, 1.0),
            ),
            base_color_texture: texture_handle,
            perceptual_roughness: 0.82,
            metallic: 0.0,
            alpha_mode: AlphaMode::Opaque,
            ..default()
        });

        let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_indices(Indices::U32(group.indices.clone()))
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, group.positions.clone())
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, group.normals.clone())
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, group.uvs.clone());
        let child = commands
            .spawn((
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(material),
                Transform::IDENTITY,
                Name::new(format!("Roblox Avatar / {}", group.material_name)),
            ))
            .id();
        commands.entity(child).set_parent(root);
    }

    Ok(groups.len())
}

fn spawn_runtime_fallback_avatar(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) -> (Entity, Entity) {
    let root = commands
        .spawn((
            PlayerController,
            Transform::from_xyz(0.0, 0.0, 0.0),
            Name::new("Player"),
        ))
        .id();
    let visual = commands
        .spawn((
            PlayerVisual,
            Transform::IDENTITY,
            Name::new("AvatarVisual"),
        ))
        .id();
    commands.entity(visual).set_parent(root);

    let parts = [
        ("Head", ObjectKind::Sphere, Vec3::new(0.0, 3.65, 0.0), Vec3::splat(0.46), [0.88, 0.66, 0.48, 1.0], LimbRole::Head),
        ("Torso", ObjectKind::Block, Vec3::new(0.0, 2.35, 0.0), Vec3::new(0.72, 0.92, 0.42), [0.18, 0.43, 0.82, 1.0], LimbRole::Torso),
        ("LeftArm", ObjectKind::Cylinder, Vec3::new(-0.88, 2.35, 0.0), Vec3::new(0.24, 0.78, 0.24), [0.88, 0.66, 0.48, 1.0], LimbRole::LeftArm),
        ("RightArm", ObjectKind::Cylinder, Vec3::new(0.88, 2.35, 0.0), Vec3::new(0.24, 0.78, 0.24), [0.88, 0.66, 0.48, 1.0], LimbRole::RightArm),
        ("LeftLeg", ObjectKind::Cylinder, Vec3::new(-0.34, 0.85, 0.0), Vec3::new(0.29, 0.82, 0.29), [0.12, 0.19, 0.32, 1.0], LimbRole::LeftLeg),
        ("RightLeg", ObjectKind::Cylinder, Vec3::new(0.34, 0.85, 0.0), Vec3::new(0.29, 0.82, 0.29), [0.12, 0.19, 0.32, 1.0], LimbRole::RightLeg),
    ];

    for (name, kind, position, scale, color, role) in parts {
        let rotation = Quat::IDENTITY;
        let child = commands
            .spawn((
                Mesh3d(mesh_for_kind(kind, meshes)),
                MeshMaterial3d(materials.add(material_for_color(color))),
                Transform {
                    translation: position,
                    rotation,
                    scale,
                },
                CharacterLimb {
                    role,
                    base_rotation: rotation,
                },
                FallbackAvatarPart,
                Name::new(format!("Player_{name}")),
            ))
            .id();
        commands.entity(child).set_parent(visual);
    }

    (root, visual)
}

fn apply_avatar_download(
    mut commands: Commands,
    mut runtime: ResMut<PlayerRuntime>,
    mut state: ResMut<EditorState>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    placeholders: Query<Entity, With<FallbackAvatarPart>>,
) {
    let mut result = None;
    if let Some(receiver) = runtime.receiver.as_ref() {
        if let Ok(receiver) = receiver.lock() {
            match receiver.try_recv() {
                Ok(value) => result = Some(value),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    result = Some(Err(String::from("Загрузка Roblox-аватара оборвалась")));
                }
            }
        }
    }

    let Some(result) = result else {
        return;
    };
    runtime.receiver = None;

    match result {
        Ok(avatar) => {
            let Some(visual) = runtime.visual else {
                return;
            };
            match spawn_downloaded_avatar(
                &mut commands,
                visual,
                &avatar,
                &mut meshes,
                &mut materials,
                &mut images,
            ) {
                Ok(groups) => {
                    // Only remove the fallback after the real avatar geometry
                    // has been parsed and all of its mesh parts were queued.
                    for entity in &placeholders {
                        commands.entity(entity).despawn_recursive();
                    }
                    runtime.avatar_username = avatar.username.clone();
                    state.status = format!(
                        "Загружен Roblox-аватар @{} (ID {}): {} частей OBJ и {} текстур. WASD — движение, Space — прыжок.",
                        avatar.username,
                        avatar.user_id,
                        groups,
                        avatar.textures.len()
                    );
                }
                Err(error) => {
                    state.status = format!("Не удалось собрать 3D-аватар: {error}. Базовый персонаж оставлен.");
                }
            }
        }
        Err(error) => {
            state.status = format!("Ошибка загрузки Roblox-аватара: {error}. Используется базовый персонаж.");
        }
    }
}

fn player_controller(
    time: Res<Time>,
    keyboard: Res<ButtonInput<KeyCode>>,
    mut contexts: EguiContexts,
    state: Res<EditorState>,
    orbit: Res<OrbitCamera>,
    mut runtime: ResMut<PlayerRuntime>,
    mut players: Query<&mut Transform, With<PlayerController>>,
) {
    if !state.playing {
        return;
    }
    let context = contexts.ctx_mut();
    if context.wants_keyboard_input() {
        return;
    }

    let Some(root) = runtime.root else {
        return;
    };
    let Ok(mut transform) = players.get_mut(root) else {
        return;
    };

    let dt = time.delta_secs().min(0.05);
    let forward = Vec3::new(-orbit.yaw.cos(), 0.0, -orbit.yaw.sin());
    let right = Vec3::new(orbit.yaw.sin(), 0.0, -orbit.yaw.cos());
    let mut direction = Vec3::ZERO;

    if keyboard.pressed(KeyCode::KeyW) { direction += forward; }
    if keyboard.pressed(KeyCode::KeyS) { direction -= forward; }
    if keyboard.pressed(KeyCode::KeyD) { direction += right; }
    if keyboard.pressed(KeyCode::KeyA) { direction -= right; }

    runtime.moving = direction.length_squared() > 0.001;
    if runtime.moving {
        direction = direction.normalize();
        let speed = if keyboard.pressed(KeyCode::ShiftLeft) || keyboard.pressed(KeyCode::ShiftRight) {
            10.5
        } else {
            6.5
        };
        transform.translation += direction * speed * dt;
        transform.rotation = Quat::from_rotation_y(direction.x.atan2(direction.z));
        runtime.walk_phase += dt * speed * 1.45;
    }

    if runtime.grounded && keyboard.just_pressed(KeyCode::Space) {
        runtime.velocity.y = 8.5;
        runtime.grounded = false;
    }

    runtime.velocity.y -= 24.0 * dt;
    transform.translation.y += runtime.velocity.y * dt;

    if transform.translation.y <= 0.0 {
        transform.translation.y = 0.0;
        runtime.velocity.y = 0.0;
        runtime.grounded = true;
    }
}

fn animate_fallback_avatar(
    runtime: Res<PlayerRuntime>,
    mut parts: Query<
        (&mut Transform, &CharacterLimb),
        (With<FallbackAvatarPart>, Without<PlayerVisual>),
    >,
    mut visuals: Query<
        &mut Transform,
        (With<PlayerVisual>, Without<FallbackAvatarPart>),
    >,
) {
    if let Some(visual) = runtime.visual {
        if let Ok(mut transform) = visuals.get_mut(visual) {
            transform.translation.y = if runtime.moving {
                (runtime.walk_phase * 2.0).sin().abs() * 0.045
            } else {
                0.0
            };
            transform.rotation = if runtime.moving {
                Quat::from_rotation_z((runtime.walk_phase * 2.0).sin() * 0.012)
            } else {
                Quat::IDENTITY
            };
        }
    }

    if !runtime.moving {
        for (mut transform, limb) in &mut parts {
            transform.rotation = limb.base_rotation;
        }
        return;
    }

    let swing = runtime.walk_phase.sin() * 0.58;
    for (mut transform, limb) in &mut parts {
        let angle = match limb.role {
            LimbRole::LeftArm => swing,
            LimbRole::RightArm => -swing,
            LimbRole::LeftLeg => -swing,
            LimbRole::RightLeg => swing,
            LimbRole::Torso | LimbRole::Head => 0.0,
        };
        transform.rotation = limb.base_rotation * Quat::from_rotation_x(angle);
    }
}

fn read_part_transform(instance: &rbx_dom_weak::Instance) -> (Vec3, Quat) {
    let cframe = match instance.properties.get(&ustr("CFrame")) {
        Some(Variant::CFrame(value)) => Some(*value),
        Some(Variant::OptionalCFrame(Some(value))) => Some(*value),
        _ => None,
    };

    if let Some(cframe) = cframe {
        let matrix = Mat3::from_cols(
            Vec3::new(
                cframe.orientation.x.x,
                cframe.orientation.x.y,
                cframe.orientation.x.z,
            ),
            Vec3::new(
                cframe.orientation.y.x,
                cframe.orientation.y.y,
                cframe.orientation.y.z,
            ),
            Vec3::new(
                cframe.orientation.z.x,
                cframe.orientation.z.y,
                cframe.orientation.z.z,
            ),
        );
        return (
            Vec3::new(cframe.position.x, cframe.position.y, cframe.position.z),
            Quat::from_mat3(&matrix).normalize(),
        );
    }

    let position = read_vector3(instance, "Position").unwrap_or(Vec3::ZERO);
    let orientation = read_vector3(instance, "Orientation").unwrap_or(Vec3::ZERO);
    let rotation = Quat::from_euler(
        EulerRot::XYZ,
        orientation.x.to_radians(),
        orientation.y.to_radians(),
        orientation.z.to_radians(),
    );
    (position, rotation)
}

fn read_part_kind(instance: &rbx_dom_weak::Instance) -> ObjectKind {
    match instance.properties.get(&ustr("Shape")) {
        Some(Variant::EnumItem(value)) if value.ty == "PartType" => match value.value {
            0 => ObjectKind::Sphere,
            2 => ObjectKind::Cylinder,
            _ => ObjectKind::Block,
        },
        Some(Variant::Enum(value)) => match value.to_u32() {
            0 => ObjectKind::Sphere,
            2 => ObjectKind::Cylinder,
            _ => ObjectKind::Block,
        },
        _ => ObjectKind::Block,
    }
}

fn is_supported_part_class(class: &str) -> bool {
    matches!(
        class,
        "Part"
            | "MeshPart"
            | "UnionOperation"
            | "WedgePart"
            | "CornerWedgePart"
            | "TrussPart"
            | "SpawnLocation"
            | "Seat"
            | "VehicleSeat"
    )
}

fn import_roblox_place(path: &Path) -> Result<ImportedPlace, String> {
    let file = File::open(path)
        .map_err(|error| format!("Не удалось открыть файл: {error}"))?;
    let reader = BufReader::new(file);
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let dom: WeakDom = match extension.as_str() {
        "rbxlx" | "rbxmx" => rbx_xml::from_reader_default(reader)
            .map_err(|error| format!("Ошибка разбора Roblox XML: {error}"))?,
        "rbxl" | "rbxm" => rbx_binary::from_reader(reader)
            .map_err(|error| format!("Ошибка разбора Roblox binary: {error}"))?,
        _ => return Err("Поддерживаются только файлы .rbxl и .rbxlx (также .rbxm/.rbxmx для моделей).".to_string()),
    };

    let mut imported = ImportedPlace::default();
    let mut part_indices = HashMap::<rbx_dom_weak::types::Ref, usize>::new();

    // Pass 1: parse BaseParts and scripts. The referent map lets the second pass
    // attach Roblox texture/decal instances to the correct part.
    for instance in dom.descendants() {
        let class = instance.class.as_str();

        if is_supported_part_class(class) {
            let (position, rotation) = read_part_transform(instance);
            let size = read_vector3(instance, "Size").unwrap_or(Vec3::splat(2.0));
            let anchored = matches!(
                instance.properties.get(&ustr("Anchored")),
                Some(Variant::Bool(true))
            );
            let kind = if class == "Part" {
                read_part_kind(instance)
            } else {
                ObjectKind::Block
            };

            if class != "Part" {
                imported.mesh_proxies += 1;
            }

            let texture_id = ["TextureID", "TextureId"]
                .iter()
                .find_map(|property| read_asset_id(instance, property));
            let index = imported.parts.len();
            part_indices.insert(instance.referent(), index);

            imported.parts.push(ImportedPart {
                name: if instance.name.is_empty() {
                    class.to_string()
                } else {
                    instance.name.clone()
                },
                kind,
                position,
                rotation,
                scale: (size * 0.5).max(Vec3::splat(0.025)),
                color: read_color(instance),
                anchored,
                texture_id,
                face_textures: Vec::new(),
            });
            continue;
        }

        if matches!(class, "Script" | "LocalScript" | "ModuleScript") {
            if let Some(Variant::String(source)) =
                instance.properties.get(&ustr("Source"))
            {
                imported.scripts.push(ScriptDocument {
                    name: format!("{} - {}", class, instance.name),
                    source: source.clone(),
                });
            } else {
                imported.ignored_instances += 1;
            }
            continue;
        }

        if !matches!(
            class,
            "DataModel"
                | "Workspace"
                | "Folder"
                | "Model"
                | "Lighting"
                | "Players"
                | "ReplicatedStorage"
                | "ReplicatedFirst"
                | "ServerStorage"
                | "ServerScriptService"
                | "StarterGui"
                | "StarterPack"
                | "StarterPlayer"
                | "SoundService"
                | "Teams"
                | "Camera"
                | "Decal"
                | "Texture"
                | "SurfaceAppearance"
        ) {
            imported.ignored_instances += 1;
        }
    }

    // Pass 2: resolve the numeric image IDs of face textures and SurfaceAppearance.
    for instance in dom.descendants() {
        let class = instance.class.as_str();
        let Some(parent_index) = part_indices.get(&instance.parent()).copied() else {
            continue;
        };

        if matches!(class, "Decal" | "Texture") {
            if let Some(asset_id) = ["Texture", "TextureContent"]
                .iter()
                .find_map(|property| read_asset_id(instance, property))
            {
                imported.parts[parent_index]
                    .face_textures
                    .push(ImportedFaceTexture {
                        asset_id,
                        face: read_face_index(instance),
                    });
            }
        } else if class == "SurfaceAppearance" {
            if let Some(asset_id) = ["ColorMap", "ColorMapContent"]
                .iter()
                .find_map(|property| read_asset_id(instance, property))
            {
                imported.parts[parent_index].texture_id = Some(asset_id);
            }
        }
    }

    if imported.parts.is_empty() && imported.scripts.is_empty() {
        return Err(
            "Файл прочитан, но в нём не найдено поддерживаемых BasePart или Script-объектов."
                .to_string(),
        );
    }

    Ok(imported)
}

fn setup_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut state: ResMut<EditorState>,
) {
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(14.0, 12.0, 16.0).looking_at(Vec3::ZERO, Vec3::Y),
        EditorCamera,
    ));

    commands.spawn((
        DirectionalLight {
            illuminance: 15_000.0,
            // Shadow maps are costly in huge imported Roblox scenes.
            shadows_enabled: false,
            ..default()
        },
        Transform::from_xyz(8.0, 18.0, 9.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    let floor_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.12, 0.14, 0.17),
        perceptual_roughness: 1.0,
        ..default()
    });
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(160.0, 160.0))),
        MeshMaterial3d(floor_material),
        Transform::from_xyz(0.0, -0.035, 0.0),
    ));

    let grid_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.21, 0.24, 0.29),
        unlit: true,
        ..default()
    });
    let axis_x_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.55, 0.20, 0.20),
        unlit: true,
        ..default()
    });
    let axis_z_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.18, 0.30, 0.58),
        unlit: true,
        ..default()
    });

    for n in -60..=60 {
        let n = n as f32;
        let x_material = if n == 0.0 {
            axis_x_material.clone()
        } else {
            grid_material.clone()
        };
        let z_material = if n == 0.0 {
            axis_z_material.clone()
        } else {
            grid_material.clone()
        };
        commands.spawn((
            Mesh3d(meshes.add(Cuboid::new(0.018, 0.008, 120.0))),
            MeshMaterial3d(x_material),
            Transform::from_xyz(n, 0.008, 0.0),
        ));
        commands.spawn((
            Mesh3d(meshes.add(Cuboid::new(120.0, 0.008, 0.018))),
            MeshMaterial3d(z_material),
            Transform::from_xyz(0.0, 0.009, n),
        ));
    }

    let initial = spawn_new_object(
        &mut commands,
        &mut meshes,
        &mut materials,
        &mut state,
        ObjectKind::Block,
    );
    state.selected = Some(initial);
}

fn mesh_for_kind(kind: ObjectKind, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
    match kind {
        ObjectKind::Block => meshes.add(Cuboid::new(2.0, 2.0, 2.0)),
        ObjectKind::Sphere => meshes.add(Sphere::new(1.0).mesh().uv(32, 18)),
        ObjectKind::Cylinder => meshes.add(Cylinder::new(1.0, 2.0)),
    }
}

fn material_for_color(color: [f32; 4]) -> StandardMaterial {
    StandardMaterial {
        base_color: Color::srgba(color[0], color[1], color[2], color[3]),
        metallic: 0.04,
        perceptual_roughness: 0.68,
        ..default()
    }
}

fn spawn_new_object(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    state: &mut EditorState,
    kind: ObjectKind,
) -> Entity {
    let id = state.next_id;
    state.next_id += 1;
    let color = kind.default_color();
    let entity = commands
        .spawn((
            Mesh3d(mesh_for_kind(kind, meshes)),
            MeshMaterial3d(materials.add(material_for_color(color))),
            Transform::from_xyz(0.0, 1.0, 0.0),
            Name::new(format!("{} {}", kind.label(), id)),
            EditorObject {
                id,
                kind,
                color,
                anchored: true,
                velocity: Vec3::ZERO,
            },
        ))
        .id();

    state.selected = Some(entity);
    state.status = format!("Создан объект: {} {}", kind.label(), id);
    entity
}

fn spawn_character_part(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    state: &mut EditorState,
    name: &str,
    kind: ObjectKind,
    position: Vec3,
    scale: Vec3,
    color: [f32; 4],
    role: LimbRole,
    rotation: Quat,
) -> Entity {
    let id = state.next_id;
    state.next_id += 1;
    commands
        .spawn((
            Mesh3d(mesh_for_kind(kind, meshes)),
            MeshMaterial3d(materials.add(material_for_color(color))),
            Transform {
                translation: position,
                rotation,
                scale,
            },
            Name::new(name.to_string()),
            EditorObject {
                id,
                kind,
                color,
                anchored: true,
                velocity: Vec3::ZERO,
            },
            CharacterLimb {
                role,
                base_rotation: rotation,
            },
        ))
        .id()
}

fn spawn_player(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    state: &mut EditorState,
) {
    let shirt = [0.18, 0.43, 0.82, 1.0];
    let pants = [0.12, 0.19, 0.32, 1.0];
    let skin = [0.88, 0.66, 0.48, 1.0];
    let dark = [0.10, 0.12, 0.16, 1.0];
    let parts = [
        ("Player_Torso", ObjectKind::Cylinder, Vec3::new(0.0, 2.35, 0.0), Vec3::new(0.68, 0.85, 0.48), shirt, LimbRole::Torso, Quat::IDENTITY),
        ("Player_Head", ObjectKind::Sphere, Vec3::new(0.0, 3.65, 0.0), Vec3::splat(0.46), skin, LimbRole::Head, Quat::IDENTITY),
        ("Player_LeftArm", ObjectKind::Cylinder, Vec3::new(-0.88, 2.36, 0.0), Vec3::new(0.24, 0.78, 0.24), skin, LimbRole::LeftArm, Quat::from_rotation_z(-0.08)),
        ("Player_RightArm", ObjectKind::Cylinder, Vec3::new(0.88, 2.36, 0.0), Vec3::new(0.24, 0.78, 0.24), skin, LimbRole::RightArm, Quat::from_rotation_z(0.08)),
        ("Player_LeftLeg", ObjectKind::Cylinder, Vec3::new(-0.34, 0.85, 0.0), Vec3::new(0.29, 0.82, 0.29), pants, LimbRole::LeftLeg, Quat::IDENTITY),
        ("Player_RightLeg", ObjectKind::Cylinder, Vec3::new(0.34, 0.85, 0.0), Vec3::new(0.29, 0.82, 0.29), pants, LimbRole::RightLeg, Quat::IDENTITY),
    ];

    let mut last = None;
    for (name, kind, position, scale, color, role, rotation) in parts {
        last = Some(spawn_character_part(
            commands, meshes, materials, state, name, kind, position, scale, color, role, rotation,
        ));
    }

    // Small shoes make the placeholder rig easier to read in the viewport.
    for (name, x) in [("Player_LeftFoot", -0.34), ("Player_RightFoot", 0.34)] {
        let id = state.next_id;
        state.next_id += 1;
        last = Some(commands.spawn((
            Mesh3d(meshes.add(Cuboid::new(0.62, 0.28, 0.86))),
            MeshMaterial3d(materials.add(material_for_color(dark))),
            Transform::from_xyz(x, 0.22, -0.12),
            Name::new(name.to_string()),
            EditorObject {
                id,
                kind: ObjectKind::Block,
                color: dark,
                anchored: true,
                velocity: Vec3::ZERO,
            },
        )).id());
    }

    state.selected = last;
    state.status = "Добавлен базовый персонаж Player (цилиндрический R6-прототип)".to_string();
}

fn camera_controls(
    time: Res<Time>,
    keyboard: Res<ButtonInput<KeyCode>>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    mut mouse_motion: EventReader<MouseMotion>,
    mut mouse_wheel: EventReader<MouseWheel>,
    mut contexts: EguiContexts,
    mut orbit: ResMut<OrbitCamera>,
    state: Res<EditorState>,
    objects: Query<&GlobalTransform>,
    players: Query<&GlobalTransform, With<PlayerController>>,
    mut cameras: Query<&mut Transform, With<EditorCamera>>,
) {
    let context = contexts.ctx_mut();
    let pointer_over_ui = context.is_pointer_over_area();
    let keyboard_over_ui = context.wants_keyboard_input();
    let dt = time.delta_secs();

    let mut motions = Vec::new();
    for event in mouse_motion.read() {
        motions.push(event.delta);
    }

    if !pointer_over_ui && mouse_buttons.pressed(MouseButton::Right) {
        for delta in &motions {
            // Roblox-style orbit: dragging right turns the view right; dragging down looks down.
            orbit.yaw += delta.x * 0.0055;
            orbit.pitch = (orbit.pitch - delta.y * 0.0055).clamp(-1.35, 1.35);
        }
    } else if !pointer_over_ui && mouse_buttons.pressed(MouseButton::Middle) {
        let pan_speed = (orbit.distance * 0.0018).max(0.006);
        let right = Vec3::new(orbit.yaw.sin(), 0.0, -orbit.yaw.cos());
        for delta in &motions {
            orbit.focus += right * (-delta.x * pan_speed);
            orbit.focus += Vec3::Y * (delta.y * pan_speed);
        }
    }

    for event in mouse_wheel.read() {
        if !pointer_over_ui {
            orbit.distance = (orbit.distance * (-event.y * 0.12).exp()).clamp(2.0, 180.0);
        }
    }

    if state.playing {
        if let Some(player) = players.iter().next() {
            orbit.focus = player.translation() + Vec3::Y * 2.45;
        }
    }

    if !keyboard_over_ui && !state.playing {
        if keyboard.just_pressed(KeyCode::KeyF) {
            if let Some(entity) = state.selected {
                if let Ok(global) = objects.get(entity) {
                    orbit.focus = global.translation();
                }
            }
        }

        let forward = Vec3::new(-orbit.yaw.cos(), 0.0, -orbit.yaw.sin());
        let right = Vec3::new(orbit.yaw.sin(), 0.0, -orbit.yaw.cos());
        let mut movement = Vec3::ZERO;

        if keyboard.pressed(KeyCode::KeyW) { movement += forward; }
        if keyboard.pressed(KeyCode::KeyS) { movement -= forward; }
        if keyboard.pressed(KeyCode::KeyD) { movement += right; }
        if keyboard.pressed(KeyCode::KeyA) { movement -= right; }
        if keyboard.pressed(KeyCode::KeyE) { movement += Vec3::Y; }
        if keyboard.pressed(KeyCode::KeyQ) { movement -= Vec3::Y; }

        if movement.length_squared() > 0.0 {
            let boost = if keyboard.pressed(KeyCode::ShiftLeft) || keyboard.pressed(KeyCode::ShiftRight) { 3.5 } else { 1.0 };
            let speed = (orbit.distance * 0.55).clamp(5.0, 35.0) * boost;
            orbit.focus += movement.normalize() * speed * dt;
        }
    }

    let horizontal = orbit.pitch.cos();
    let offset = Vec3::new(
        orbit.yaw.cos() * horizontal,
        orbit.pitch.sin(),
        orbit.yaw.sin() * horizontal,
    ) * orbit.distance;

    for mut transform in &mut cameras {
        transform.translation = orbit.focus + offset;
        transform.look_at(orbit.focus, Vec3::Y);
    }
}

fn make_view_ray(
    cursor: Vec2,
    cameras: &Query<(&Camera, &GlobalTransform), With<EditorCamera>>,
) -> Option<(Vec3, Vec3)> {
    let (camera, camera_transform) = cameras.iter().next()?;
    let ray = camera.viewport_to_world(camera_transform, cursor).ok()?;
    Some((ray.origin, ray.direction.as_vec3()))
}

fn ray_aabb(origin: Vec3, direction: Vec3, center: Vec3, half: Vec3) -> Option<f32> {
    let min = center - half;
    let max = center + half;
    let mut near = 0.0_f32;
    let mut far = f32::INFINITY;

    for axis in 0..3 {
        let o = origin[axis];
        let d = direction[axis];
        if d.abs() < 0.000001 {
            if o < min[axis] || o > max[axis] {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let mut t1 = (min[axis] - o) * inv;
            let mut t2 = (max[axis] - o) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            near = near.max(t1);
            far = far.min(t2);
            if near > far {
                return None;
            }
        }
    }

    if far >= 0.0 { Some(near) } else { None }
}

fn object_world_half_extents(global: &GlobalTransform, object: &EditorObject) -> Vec3 {
    let matrix = global.compute_matrix();
    let local = object.kind.half_extents();
    let x = matrix.transform_vector3(Vec3::X);
    let y = matrix.transform_vector3(Vec3::Y);
    let z = matrix.transform_vector3(Vec3::Z);
    x.abs() * local.x + y.abs() * local.y + z.abs() * local.z
}

fn ray_to_horizontal_plane(origin: Vec3, direction: Vec3, y: f32) -> Option<Vec3> {
    if direction.y.abs() < 0.00001 {
        return None;
    }
    let distance = (y - origin.y) / direction.y;
    if distance < 0.0 {
        return None;
    }
    Some(origin + direction * distance)
}

fn viewport_interaction(
    mut contexts: EguiContexts,
    windows: Query<&Window, With<PrimaryWindow>>,
    keyboard: Res<ButtonInput<KeyCode>>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    cameras: Query<(&Camera, &GlobalTransform), With<EditorCamera>>,
    mut state: ResMut<EditorState>,
    mut drag: ResMut<DragState>,
    mut objects: Query<(Entity, &GlobalTransform, &mut Transform, &EditorObject)>,
) {
    let context = contexts.ctx_mut();
    if state.playing {
        drag.active = false;
        drag.entity = None;
        return;
    }
    let pointer_over_ui = context.is_pointer_over_area();
    if !context.wants_keyboard_input() {
        if keyboard.just_pressed(KeyCode::Digit1) { state.tool = TransformTool::Select; }
        if keyboard.just_pressed(KeyCode::Digit2) { state.tool = TransformTool::Move; }
        if keyboard.just_pressed(KeyCode::Digit3) { state.tool = TransformTool::Rotate; }
        if keyboard.just_pressed(KeyCode::Digit4) { state.tool = TransformTool::Scale; }
        if keyboard.just_pressed(KeyCode::Escape) { drag.active = false; }
    }

    let Some(window) = windows.iter().next() else { return; };
    let Some(cursor) = window.cursor_position() else { return; };

    if mouse_buttons.just_pressed(MouseButton::Left) && !pointer_over_ui {
        let mut picked: Option<(Entity, f32)> = None;
        if let Some((origin, direction)) = make_view_ray(cursor, &cameras) {
            for (entity, global, _, object) in objects.iter_mut() {
                let half = object_world_half_extents(global, object) * 1.06;
                if let Some(distance) = ray_aabb(origin, direction, global.translation(), half) {
                    if picked.map(|(_, best)| distance < best).unwrap_or(true) {
                        picked = Some((entity, distance));
                    }
                }
            }
        }

        drag.active = false;
        if let Some((entity, _)) = picked {
            state.selected = Some(entity);
            state.status = "Объект выбран в 3D-сцене".to_string();

            if state.tool != TransformTool::Select {
                if let Ok((_, _, transform, _)) = objects.get_mut(entity) {
                    drag.entity = Some(entity);
                    drag.start_cursor = cursor;
                    drag.start_transform = transform.clone();
                    drag.plane_y = transform.translation.y;
                    if state.tool == TransformTool::Move {
                        if let Some((origin, direction)) = make_view_ray(cursor, &cameras) {
                            if let Some(point) = ray_to_horizontal_plane(origin, direction, drag.plane_y) {
                                drag.grab_offset = transform.translation - point;
                            } else {
                                drag.grab_offset = Vec3::ZERO;
                            }
                        }
                    }
                    drag.active = true;
                }
            }
        } else {
            state.selected = None;
            state.status = "Ничего не выбрано".to_string();
        }
    }

    if drag.active && mouse_buttons.pressed(MouseButton::Left) {
        if let Some(entity) = drag.entity {
            if let Ok((_, _, mut transform, _)) = objects.get_mut(entity) {
                match state.tool {
                    TransformTool::Select => {}
                    TransformTool::Move => {
                        if let Some((origin, direction)) = make_view_ray(cursor, &cameras) {
                            if let Some(point) = ray_to_horizontal_plane(origin, direction, drag.plane_y) {
                                let mut position = point + drag.grab_offset;
                                if state.snap_enabled {
                                    position.x = position.x.round();
                                    position.z = position.z.round();
                                }
                                transform.translation = position;
                            }
                        }
                    }
                    TransformTool::Rotate => {
                        let amount = (cursor.x - drag.start_cursor.x) * 0.012;
                        transform.rotation = drag.start_transform.rotation * Quat::from_rotation_y(amount);
                    }
                    TransformTool::Scale => {
                        let factor = (1.0 - (cursor.y - drag.start_cursor.y) * 0.01).clamp(0.05, 20.0);
                        transform.scale = (drag.start_transform.scale * factor).max(Vec3::splat(0.05));
                    }
                }
            }
        }
    }

    if !mouse_buttons.pressed(MouseButton::Left) {
        drag.active = false;
        drag.entity = None;
    }
}

fn draw_selection(
    mut gizmos: Gizmos,
    state: Res<EditorState>,
    objects: Query<(&GlobalTransform, &EditorObject)>,
) {
    if state.playing {
        return;
    }
    let Some(entity) = state.selected else { return; };
    let Ok((global, object)) = objects.get(entity) else { return; };

    let center = global.translation();
    let half = object_world_half_extents(global, object);
    let min = center - half;
    let max = center + half;
    let corners = [
        Vec3::new(min.x, min.y, min.z),
        Vec3::new(max.x, min.y, min.z),
        Vec3::new(max.x, max.y, min.z),
        Vec3::new(min.x, max.y, min.z),
        Vec3::new(min.x, min.y, max.z),
        Vec3::new(max.x, min.y, max.z),
        Vec3::new(max.x, max.y, max.z),
        Vec3::new(min.x, max.y, max.z),
    ];
    let edges = [
        (0, 1), (1, 2), (2, 3), (3, 0),
        (4, 5), (5, 6), (6, 7), (7, 4),
        (0, 4), (1, 5), (2, 6), (3, 7),
    ];
    let outline = Color::srgb(0.15, 0.68, 1.0);
    for (a, b) in edges {
        gizmos.line(corners[a], corners[b], outline);
    }

    if state.tool == TransformTool::Move {
        gizmos.line(center, center + Vec3::X * 2.5, Color::srgb(0.95, 0.22, 0.20));
        gizmos.line(center, center + Vec3::Y * 2.5, Color::srgb(0.25, 0.90, 0.35));
        gizmos.line(center, center + Vec3::Z * 2.5, Color::srgb(0.20, 0.45, 1.0));
    }
}

fn editor_ui(
    mut contexts: EguiContexts,
    mut commands: Commands,
    mut state: ResMut<EditorState>,
    mut scripts: ResMut<ScriptWorkspace>,
    mut objects: Query<(
        Entity,
        &mut Transform,
        &mut Name,
        &mut EditorObject,
        &Mesh3d,
        &MeshMaterial3d<StandardMaterial>,
        Option<&CharacterLimb>,
    )>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut orbit: ResMut<OrbitCamera>,
    mut texture_import: ResMut<TextureImportState>,
    mut player_runtime: ResMut<PlayerRuntime>,
) {
    let ctx = contexts.ctx_mut();
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = egui::Color32::from_rgb(27, 30, 37);
    visuals.window_fill = egui::Color32::from_rgb(30, 34, 42);
    visuals.extreme_bg_color = egui::Color32::from_rgb(17, 19, 24);
    visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(37, 42, 52);
    visuals.selection.bg_fill = egui::Color32::from_rgb(35, 105, 166);
    ctx.set_visuals(visuals);

    let rows: Vec<(Entity, String, ObjectKind)> = objects
        .iter_mut()
        .map(|(entity, _, name, object, _, _, _)| (entity, name.as_str().to_string(), object.kind))
        .collect();

    let mut create_kind: Option<ObjectKind> = None;
    let mut create_player = false;
    let mut delete_selected = false;
    let mut duplicate_selected = false;
    let mut save_project = false;
    let mut load_project = false;
    let mut new_script = false;
    let mut delete_script = false;
    let mut run_script_source: Option<String> = None;
    let mut import_roblox_path: Option<PathBuf> = None;
    let mut start_game_request: Option<(String, String)> = None;

    egui::TopBottomPanel::top("realengine_toolbar")
        .exact_height(72.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.heading(
                    egui::RichText::new("RealEngine")
                        .strong()
                        .color(egui::Color32::from_rgb(105, 180, 255)),
                );
                ui.label(egui::RichText::new("STUDIO").small().strong().color(egui::Color32::LIGHT_GRAY));
                ui.separator();

                if ui.selectable_label(state.tool == TransformTool::Select, "↖ Выбор [1]").clicked() {
                    state.tool = TransformTool::Select;
                }
                if ui.selectable_label(state.tool == TransformTool::Move, "✥ Переместить [2]").clicked() {
                    state.tool = TransformTool::Move;
                }
                if ui.selectable_label(state.tool == TransformTool::Rotate, "⟳ Вращать [3]").clicked() {
                    state.tool = TransformTool::Rotate;
                }
                if ui.selectable_label(state.tool == TransformTool::Scale, "□ Масштаб [4]").clicked() {
                    state.tool = TransformTool::Scale;
                }

                ui.separator();
                if ui.button("＋ Блок").clicked() { create_kind = Some(ObjectKind::Block); }
                if ui.button("＋ Сфера").clicked() { create_kind = Some(ObjectKind::Sphere); }
                if ui.button("＋ Цилиндр").clicked() { create_kind = Some(ObjectKind::Cylinder); }
                if ui.button("♟ Персонаж").clicked() { create_player = true; }

                ui.separator();
                if ui.button("Копировать").clicked() { duplicate_selected = true; }
                if ui.button("Удалить").clicked() { delete_selected = true; }
                ui.checkbox(&mut state.snap_enabled, "Привязка 1");

                ui.separator();
                let play_label = if state.playing { "■ Стоп" } else { "▶ Играть" };
                if ui.button(play_label).clicked() {
                    if state.playing {
                        state.playing = false;
                        state.play_dialog_open = false;
                        if let Some(root) = player_runtime.root.take() {
                            commands.entity(root).despawn_recursive();
                        }
                        player_runtime.visual = None;
                        player_runtime.receiver = None;
                        player_runtime.velocity = Vec3::ZERO;
                        player_runtime.grounded = false;
                        player_runtime.moving = false;
                        state.status = "Тестовый режим остановлен".to_string();
                    } else {
                        state.play_dialog_open = true;
                    }
                }
            });

            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Проект").strong());
                ui.add(egui::TextEdit::singleline(&mut state.project_path).desired_width(260.0));
                if ui.button("Сохранить").clicked() { save_project = true; }
                if ui.button("Открыть").clicked() { load_project = true; }
                ui.separator();
                if ui.selectable_label(state.script_panel_open, "▤ Script Editor").clicked() {
                    state.script_panel_open = !state.script_panel_open;
                }
                if ui.button("＋ Script").clicked() {
                    new_script = true;
                    state.script_panel_open = true;
                }
                ui.separator();
                if ui.button("Импорт Roblox Place (.rbxl/.rbxlx)").clicked() {
                    import_roblox_path = rfd::FileDialog::new()
                        .add_filter("Roblox Place / Model", &["rbxl", "rbxlx", "rbxm", "rbxmx"])
                        .pick_file();
                }
                ui.label(egui::RichText::new(format!("Инструмент: {}", state.tool.title())).small().color(egui::Color32::LIGHT_BLUE));
                ui.label(egui::RichText::new("ПКМ — камера • F — фокус").small().color(egui::Color32::GRAY));
            });
        });

    egui::SidePanel::left("realengine_explorer")
        .default_width(242.0)
        .resizable(true)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Explorer");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("＋").clicked() { create_kind = Some(ObjectKind::Block); }
                });
            });
            ui.separator();
            ui.label(egui::RichText::new("WORKSPACE").small().strong().color(egui::Color32::from_rgb(110, 170, 220)));

            egui::ScrollArea::vertical().show_rows(ui, 20.0, rows.len(), |ui, visible_rows| {
                for index in visible_rows {
                    let (entity, name, kind) = &rows[index];
                    let selected = state.selected == Some(*entity);
                    let label = format!("▣  {}  {}", kind.label(), name);
                    if ui.selectable_label(selected, label).clicked() {
                        state.selected = Some(*entity);
                    }
                }
            });

            ui.add_space(10.0);
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("SCRIPTS").small().strong().color(egui::Color32::from_rgb(110, 170, 220)));
                if ui.small_button("＋").clicked() {
                    new_script = true;
                    state.script_panel_open = true;
                }
            });
            let mut select_script_from_explorer = None;
            for (index, script) in scripts.documents.iter().enumerate() {
                let selected = scripts.selected == Some(index);
                if ui.selectable_label(selected, format!("▤  {}", script.name)).clicked() {
                    select_script_from_explorer = Some(index);
                }
            }
            if let Some(index) = select_script_from_explorer {
                scripts.selected = Some(index);
                state.script_panel_open = true;
            }

            ui.add_space(10.0);
            ui.separator();
            if state.playing {
                ui.label(egui::RichText::new("ИГРОК").small().strong().color(egui::Color32::LIGHT_GREEN));
                ui.small("WASD — движение");
                ui.small("Shift — бег");
                ui.small("Space — прыжок");
                ui.small("ПКМ + мышь — вращение камеры");
                ui.small("Колесо — дистанция камеры");
                ui.small("■ Стоп — вернуться в редактор");
            } else {
                ui.label(egui::RichText::new("КАМЕРА").small().strong().color(egui::Color32::from_rgb(110, 170, 220)));
                ui.small("ПКМ + мышь — вращение");
                ui.small("Колесо — плавный зум");
                ui.small("Средняя кнопка — панорама");
                ui.small("WASD / Q / E — полёт");
                ui.small("Shift — ускорение, F — фокус");
                ui.small("ЛКМ — выбрать / двигать объект");
                ui.small("1 / 2 / 3 / 4 — инструменты");
            }
        });

    egui::SidePanel::right("realengine_inspector")
        .default_width(300.0)
        .resizable(true)
        .show(ctx, |ui| {
            ui.heading("Properties");
            ui.separator();

            if let Some(selected) = state.selected {
                match objects.get_mut(selected) {
                    Ok((_, mut transform, mut name, mut object, _, material_handle, character_limb)) => {
                        ui.label(
                            egui::RichText::new(object.kind.label())
                                .strong()
                                .color(egui::Color32::from_rgb(105, 180, 255)),
                        );
                        if character_limb.is_some() {
                            ui.label(egui::RichText::new("Player rig part").small().color(egui::Color32::LIGHT_GREEN));
                        }

                        let mut object_name = name.as_str().to_string();
                        ui.label("Name");
                        if ui.text_edit_singleline(&mut object_name).changed() {
                            *name = Name::new(object_name);
                        }

                        ui.add_space(8.0);
                        ui.collapsing("Transform / Position", |ui| {
                            ui.horizontal(|ui| {
                                ui.label("X");
                                ui.add(egui::DragValue::new(&mut transform.translation.x).speed(0.1));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Y");
                                ui.add(egui::DragValue::new(&mut transform.translation.y).speed(0.1));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Z");
                                ui.add(egui::DragValue::new(&mut transform.translation.z).speed(0.1));
                            });
                        });

                        ui.collapsing("Orientation", |ui| {
                            let (rx, ry, rz) = transform.rotation.to_euler(EulerRot::XYZ);
                            let mut degrees = [rx.to_degrees(), ry.to_degrees(), rz.to_degrees()];
                            let mut changed = false;
                            for (axis, value) in ["X", "Y", "Z"].iter().zip(degrees.iter_mut()) {
                                ui.horizontal(|ui| {
                                    ui.label(*axis);
                                    changed |= ui.add(egui::DragValue::new(value).speed(1.0).suffix("°")).changed();
                                });
                            }
                            if changed {
                                transform.rotation = Quat::from_euler(
                                    EulerRot::XYZ,
                                    degrees[0].to_radians(),
                                    degrees[1].to_radians(),
                                    degrees[2].to_radians(),
                                );
                            }
                        });

                        ui.collapsing("Size", |ui| {
                            ui.horizontal(|ui| {
                                ui.label("X");
                                ui.add(egui::DragValue::new(&mut transform.scale.x).speed(0.05).range(0.05..=100.0));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Y");
                                ui.add(egui::DragValue::new(&mut transform.scale.y).speed(0.05).range(0.05..=100.0));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Z");
                                ui.add(egui::DragValue::new(&mut transform.scale.z).speed(0.05).range(0.05..=100.0));
                            });
                        });

                        ui.collapsing("Appearance", |ui| {
                            let mut color = egui::Color32::from_rgba_unmultiplied(
                                (object.color[0] * 255.0) as u8,
                                (object.color[1] * 255.0) as u8,
                                (object.color[2] * 255.0) as u8,
                                (object.color[3] * 255.0) as u8,
                            );
                            if ui.color_edit_button_srgba(&mut color).changed() {
                                object.color = [
                                    color.r() as f32 / 255.0,
                                    color.g() as f32 / 255.0,
                                    color.b() as f32 / 255.0,
                                    color.a() as f32 / 255.0,
                                ];
                                if let Some(material) = materials.get_mut(&material_handle.0) {
                                    material.base_color = Color::srgba(
                                        object.color[0],
                                        object.color[1],
                                        object.color[2],
                                        object.color[3],
                                    );
                                }
                            }
                        });

                        ui.checkbox(&mut object.anchored, "Anchored");
                        ui.label(egui::RichText::new(format!("Object ID: {}", object.id)).small().color(egui::Color32::GRAY));
                    }
                    Err(_) => {
                        ui.label("Объект больше не существует.");
                    }
                }
            } else {
                ui.label("Выбери объект в Explorer или прямо в 3D-сцене.");
                ui.small("Здесь можно менять Position, Orientation, Size, Color и Anchored.");
            }
        });

    if state.script_panel_open {
        egui::TopBottomPanel::bottom("realengine_script_editor")
            .default_height(245.0)
            .min_height(140.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Script Editor");
                    ui.separator();
                    if ui.button("＋ New Script").clicked() { new_script = true; }
                    if ui.button("▶ Run").clicked() {
                        if let Some(index) = scripts.selected {
                            if let Some(document) = scripts.documents.get(index) {
                                run_script_source = Some(document.source.clone());
                            }
                        }
                    }
                    if ui.button("Удалить Script").clicked() { delete_script = true; }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Скрыть").clicked() { state.script_panel_open = false; }
                    });
                    ui.label(egui::RichText::new("Luau • встроенный язык скриптов RealEngine").small().color(egui::Color32::GRAY));
                });
                ui.separator();

                ui.columns(3, |columns| {
                    columns[0].set_min_width(150.0);
                    columns[0].label("Documents");
                    let mut selected_script_from_list = None;
                    for (index, document) in scripts.documents.iter().enumerate() {
                        if columns[0].selectable_label(scripts.selected == Some(index), &document.name).clicked() {
                            selected_script_from_list = Some(index);
                        }
                    }
                    if let Some(index) = selected_script_from_list {
                        scripts.selected = Some(index);
                    }

                    if let Some(index) = scripts.selected {
                        if let Some(document) = scripts.documents.get_mut(index) {
                            columns[1].label("Source");
                            columns[1].add(
                                egui::TextEdit::multiline(&mut document.source)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_rows(9)
                                    .code_editor(),
                            );
                        } else {
                            columns[1].label("Создай новый Script.");
                        }
                    } else {
                        columns[1].label("Создай новый Script, чтобы начать писать код.");
                    }

                    columns[2].label("Output");
                    egui::ScrollArea::vertical().stick_to_bottom(true).show(&mut columns[2], |ui| {
                        for line in &scripts.output {
                            ui.monospace(line);
                        }
                    });
                });
            });
    }

    egui::TopBottomPanel::bottom("realengine_status")
        .exact_height(26.0)
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let mode = if state.playing { "PLAY" } else { "EDIT" };
                ui.label(
                    egui::RichText::new(mode)
                        .strong()
                        .color(if state.playing { egui::Color32::LIGHT_GREEN } else { egui::Color32::from_rgb(110, 180, 255) }),
                );
                ui.separator();
                ui.label(&state.status);
                ui.separator();
                ui.label(format!("Объектов: {}", rows.len()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label("RealEngine Studio 0.8.1");
                });
            });
        });


    if state.play_dialog_open && !state.playing {
        egui::Window::new("Запуск игры")
            .collapsible(false)
            .resizable(false)
            .default_width(430.0)
            .show(ctx, |ui| {
                ui.label("Введите точный Roblox username персонажа:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.roblox_username)
                        .desired_width(390.0)
                        .hint_text("Roblox username"),
                );
                ui.add_space(8.0);
                ui.label("Open Cloud API key (нужен для 3D-модели, аксессуаров и текстур):");
                ui.add(
                    egui::TextEdit::singleline(&mut state.roblox_api_key)
                        .desired_width(390.0)
                        .password(true)
                        .hint_text("API key — хранится только в памяти этой сессии"),
                );
                ui.hyperlink_to(
                    "Создать API key в Roblox Creator Hub",
                    "https://create.roblox.com/dashboard/credentials",
                );
                ui.small("В доступах ключа включи Thumbnails → Read. Не отправляй этот ключ никому и не добавляй его в GitHub.");
                ui.separator();
                ui.label("При запуске загрузится настоящий 3D-аватар Roblox: тело, надетые аксессуары и текстуры.");
                ui.small("WASD — движение, Shift — бег, Space — прыжок. Встроенная анимация ходьбы работает в движке; исходные Roblox-анимации пока не переносятся из 3D-превью.");
                ui.horizontal(|ui| {
                    if ui.button("▶ Запустить").clicked() {
                        start_game_request = Some((
                            state.roblox_username.trim().to_string(),
                            state.roblox_api_key.trim().to_string(),
                        ));
                    }
                    if ui.button("Отмена").clicked() {
                        state.play_dialog_open = false;
                    }
                });
            });
    }

    if let Some((username, api_key)) = start_game_request {
        state.play_dialog_open = false;
        state.playing = true;
        state.selected = None;
        player_runtime.velocity = Vec3::ZERO;
        player_runtime.grounded = true;
        player_runtime.walk_phase = 0.0;
        player_runtime.moving = false;
        player_runtime.avatar_username.clear();

        if let Some(old_root) = player_runtime.root.take() {
            commands.entity(old_root).despawn_recursive();
        }
        let (root, visual) =
            spawn_runtime_fallback_avatar(&mut commands, &mut meshes, &mut materials);
        player_runtime.root = Some(root);
        player_runtime.visual = Some(visual);

        orbit.focus = Vec3::new(0.0, 2.5, 0.0);
        orbit.distance = 12.0;
        orbit.pitch = 0.18;

        if username.is_empty() {
            player_runtime.receiver = None;
            state.status = "Запущен тестовый персонаж. Введи Roblox username, чтобы загрузить свой аватар.".to_string();
        } else if api_key.is_empty() {
            player_runtime.receiver = None;
            state.status = "Для настоящего 3D-аватара нужен Open Cloud API key с Thumbnails / Read. Пока запущен базовый персонаж.".to_string();
        } else {
            state.status = format!("Ищу Roblox-пользователя @{} и загружаю его аватар...", username);
            player_runtime.receiver = Some(Mutex::new(
                start_roblox_avatar_download(username, api_key),
            ));
        }
    }

    if new_script {
        let number = scripts.documents.len() + 1;
        scripts.documents.push(ScriptDocument {
            name: format!("Script{number}"),
            source: String::from(
                "-- RealEngine uses Luau scripts.\n\
                 print(\"Hello from RealEngine!\")\n\
                 \n\
                 -- Create a block at x=0, y=3, z=0:\n\
                 spawn_block(0, 3, 0)\n\
                 \n\
                 -- Change an object's position by its Object ID:\n\
                 -- set_object_position(1, 0, 2, 0)\n"
            ),
        });
        scripts.selected = Some(scripts.documents.len() - 1);
        state.script_panel_open = true;
        state.status = "Создан новый Script".to_string();
    }

    if delete_script {
        if let Some(index) = scripts.selected {
            if index < scripts.documents.len() {
                scripts.documents.remove(index);
                scripts.selected = if scripts.documents.is_empty() { None } else { Some(0) };
                state.status = "Script удалён".to_string();
            }
        }
    }

    if let Some(source) = run_script_source {
        let queued = Arc::new(Mutex::new(Vec::<ScriptCommand>::new()));
        let print_lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let lua = Lua::new();

        let setup_result: Result<(), mlua::Error> = (|| {
            let print_target = print_lines.clone();
            let print_function = lua.create_function(move |_, values: MultiValue| {
                let message = values
                    .iter()
                    .map(|value| match value {
                        Value::String(text) => text.to_string_lossy().to_string(),
                        Value::Nil => "nil".to_string(),
                        other => format!("{other:?}"),
                    })
                    .collect::<Vec<_>>()
                    .join("\t");
                if let Ok(mut output) = print_target.lock() {
                    output.push(message);
                }
                Ok(())
            })?;
            lua.globals().set("print", print_function)?;

            let q = queued.clone();
            let spawn_block = lua.create_function(move |_, (x, y, z): (f64, f64, f64)| {
                if let Ok(mut commands) = q.lock() {
                    commands.push(ScriptCommand::SpawnBlock(Vec3::new(x as f32, y as f32, z as f32)));
                }
                Ok(())
            })?;
            lua.globals().set("spawn_block", spawn_block)?;

            let q = queued.clone();
            let set_position = lua.create_function(move |_, (id, x, y, z): (u32, f64, f64, f64)| {
                if let Ok(mut commands) = q.lock() {
                    commands.push(ScriptCommand::SetPosition(id, Vec3::new(x as f32, y as f32, z as f32)));
                }
                Ok(())
            })?;
            lua.globals().set("set_object_position", set_position)?;

            let q = queued.clone();
            let set_color = lua.create_function(move |_, (id, r, g, b): (u32, f64, f64, f64)| {
                if let Ok(mut commands) = q.lock() {
                    commands.push(ScriptCommand::SetColor(id, [
                        r.clamp(0.0, 1.0) as f32,
                        g.clamp(0.0, 1.0) as f32,
                        b.clamp(0.0, 1.0) as f32,
                        1.0,
                    ]));
                }
                Ok(())
            })?;
            lua.globals().set("set_object_color", set_color)?;

            let q = queued.clone();
            let set_anchored = lua.create_function(move |_, (id, anchored): (u32, bool)| {
                if let Ok(mut commands) = q.lock() {
                    commands.push(ScriptCommand::SetAnchored(id, anchored));
                }
                Ok(())
            })?;
            lua.globals().set("set_anchored", set_anchored)?;

            lua.load(&source).set_name("RealEngine Script").exec()
        })();

        if let Ok(lines) = print_lines.lock() {
            for line in lines.iter() {
                scripts.output.push(format!("> {line}"));
            }
        }
        match setup_result {
            Ok(()) => scripts.output.push("✓ Luau Script выполнен".to_string()),
            Err(error) => scripts.output.push(format!("✕ Luau Script error: {error}")),
        }

        let pending = queued.lock().map(|mut list| std::mem::take(&mut *list)).unwrap_or_default();
        for command in pending {
            match command {
                ScriptCommand::SpawnBlock(position) => {
                    let entity = spawn_new_object(
                        &mut commands, &mut meshes, &mut materials, &mut state, ObjectKind::Block,
                    );
                    commands.entity(entity).insert(Transform::from_translation(position));
                }
                ScriptCommand::SetPosition(id, position) => {
                    for (_, mut transform, _, object, _, _, _) in objects.iter_mut() {
                        if object.id == id { transform.translation = position; }
                    }
                }
                ScriptCommand::SetColor(id, color) => {
                    for (_, _, _, mut object, _, material, _) in objects.iter_mut() {
                        if object.id == id {
                            object.color = color;
                            if let Some(asset) = materials.get_mut(&material.0) {
                                asset.base_color = Color::srgba(color[0], color[1], color[2], color[3]);
                            }
                        }
                    }
                }
                ScriptCommand::SetAnchored(id, anchored) => {
                    for (_, _, _, mut object, _, _, _) in objects.iter_mut() {
                        if object.id == id { object.anchored = anchored; }
                    }
                }
            }
        }
        if scripts.output.len() > 150 {
            let excess = scripts.output.len() - 150;
            scripts.output.drain(0..excess);
        }
    }

    if let Some(path) = import_roblox_path {
        match import_roblox_place(&path) {
            Ok(imported) => {
                let old_entities: Vec<Entity> =
                    objects.iter_mut().map(|(entity, _, _, _, _, _, _)| entity).collect();
                for entity in old_entities {
                    commands.entity(entity).despawn_recursive();
                }

                state.selected = None;
                state.next_id = 1;

                let imported_count = imported.parts.len();
                let mut focus_sum = Vec3::ZERO;
                let mut mesh_cache = HashMap::<ObjectKind, Handle<Mesh>>::new();
                let mut material_cache =
                    HashMap::<([u8; 4], Option<String>), Handle<StandardMaterial>>::new();
                let mut decal_material_cache =
                    HashMap::<String, Handle<StandardMaterial>>::new();
                let decal_mesh = meshes.add(Plane3d::default().mesh().size(2.0, 2.0));

                let texture_ids: HashSet<String> = imported
                    .parts
                    .iter()
                    .flat_map(|part| {
                        part.texture_id
                            .iter()
                            .cloned()
                            .chain(part.face_textures.iter().map(|texture| texture.asset_id.clone()))
                    })
                    .collect();

                texture_import.material_bindings.clear();
                texture_import.expected = texture_ids.len();
                texture_import.loaded = 0;
                texture_import.failed = 0;
                texture_import.attempted = 0;
                texture_import.recent_errors.clear();

                for part in imported.parts {
                    focus_sum += part.position;
                    let id = state.next_id;
                    state.next_id += 1;

                    let mesh = mesh_cache
                        .entry(part.kind)
                        .or_insert_with(|| mesh_for_kind(part.kind, &mut meshes))
                        .clone();

                    let color_key = part.color.map(|channel| {
                        (channel.clamp(0.0, 1.0) * 255.0).round() as u8
                    });
                    let material_key = (color_key, part.texture_id.clone());
                    let material = if let Some(existing) = material_cache.get(&material_key) {
                        existing.clone()
                    } else {
                        let created = materials.add(material_for_color(part.color));
                        if let Some(asset_id) = part.texture_id.as_deref() {
                            register_texture_binding(&mut texture_import, asset_id, &created);
                        }
                        material_cache.insert(material_key, created.clone());
                        created
                    };

                    let entity = commands
                        .spawn((
                            Mesh3d(mesh),
                            MeshMaterial3d(material),
                            Transform {
                                translation: part.position,
                                rotation: part.rotation,
                                scale: part.scale,
                            },
                            Name::new(part.name),
                            EditorObject {
                                id,
                                kind: part.kind,
                                color: part.color,
                                anchored: part.anchored,
                                velocity: Vec3::ZERO,
                            },
                        ))
                        .id();

                    if state.selected.is_none() {
                        state.selected = Some(entity);
                    }

                    for face_texture in part.face_textures {
                        let decal_material = if let Some(existing) =
                            decal_material_cache.get(&face_texture.asset_id)
                        {
                            existing.clone()
                        } else {
                            let created = materials.add(StandardMaterial {
                                base_color: Color::WHITE,
                                alpha_mode: AlphaMode::Blend,
                                unlit: true,
                                perceptual_roughness: 1.0,
                                ..default()
                            });
                            register_texture_binding(
                                &mut texture_import,
                                &face_texture.asset_id,
                                &created,
                            );
                            decal_material_cache.insert(
                                face_texture.asset_id.clone(),
                                created.clone(),
                            );
                            created
                        };

                        let decal = commands
                            .spawn((
                                Mesh3d(decal_mesh.clone()),
                                MeshMaterial3d(decal_material),
                                decal_face_transform(face_texture.face),
                                Name::new(format!("Roblox Texture {}", face_texture.asset_id)),
                            ))
                            .id();
                        commands.entity(decal).set_parent(entity);
                    }
                }

                if !texture_ids.is_empty() {
                    texture_import.receiver = Some(Mutex::new(
                        start_texture_downloads(texture_ids.iter().cloned().collect()),
                    ));
                    state.status = format!(
                        "Импортировано {} деталей. Загружаю {} уникальных текстур Roblox...",
                        imported_count,
                        texture_ids.len()
                    );
                } else {
                    texture_import.receiver = None;
                }

                if imported_count > 0 {
                    orbit.focus = focus_sum / imported_count as f32;
                    orbit.distance = (imported_count as f32).sqrt().mul_add(1.7, 18.0).clamp(18.0, 100.0);
                }

                let script_count = imported.scripts.len();
                scripts.documents = imported.scripts;
                scripts.selected = if scripts.documents.is_empty() { None } else { Some(0) };
                scripts.output.push(format!(
                    "Импорт Roblox: {} деталей, {} скриптов, {} специализированных BasePart заменены блоками, {} прочих объектов пропущено.",
                    imported_count,
                    script_count,
                    imported.mesh_proxies,
                    imported.ignored_instances
                ));
                if scripts.output.len() > 150 {
                    let excess = scripts.output.len() - 150;
                    scripts.output.drain(0..excess);
                }

                let project_stem = path
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .unwrap_or("ImportedRobloxPlace");
                state.project_name = project_stem.to_string();
                state.project_path = format!("{project_stem}.realproj");
                state.script_panel_open = script_count > 0;
                if texture_ids.is_empty() {
                    state.status = format!(
                        "Импортировано: {imported_count} деталей и {script_count} скриптов. Сохрани как .realproj."
                    );
                } else {
                    state.status = format!(
                        "Импортировано: {imported_count} деталей и {script_count} скриптов. Загружаю {} текстур...",
                        texture_ids.len()
                    );
                }
                if imported.mesh_proxies > 0 || imported.ignored_instances > 0 {
                    state.status.push_str(" Некоторые Roblox-типы пока требуют конвертации.");
                }
            }
            Err(error) => {
                state.status = format!("Ошибка импорта Roblox: {error}");
            }
        }
    }

    if let Some(kind) = create_kind {
        spawn_new_object(&mut commands, &mut meshes, &mut materials, &mut state, kind);
    }

    if create_player {
        spawn_player(&mut commands, &mut meshes, &mut materials, &mut state);
    }

    if delete_selected {
        if let Some(entity) = state.selected.take() {
            // Imported Decal / Texture planes are children of their BasePart.
            commands.entity(entity).despawn_recursive();
            state.status = "Объект удалён".to_string();
        }
    }

    if duplicate_selected {
        if let Some(entity) = state.selected {
            if let Ok((_, transform, name, object, mesh, material, character_limb)) = objects.get(entity) {
                let mut copy = object.clone();
                copy.id = state.next_id;
                copy.velocity = Vec3::ZERO;
                state.next_id += 1;

                let new_entity = commands
                    .spawn((
                        mesh.clone(),
                        material.clone(),
                        transform.clone(),
                        Name::new(format!("{} Copy", name.as_str())),
                        copy,
                    ))
                    .id();
                if let Some(limb) = character_limb {
                    commands.entity(new_entity).insert(*limb);
                }
                state.selected = Some(new_entity);
                state.status = "Объект скопирован".to_string();
            }
        }
    }

    if save_project {
        let saved_objects: Vec<SavedObject> = objects
            .iter_mut()
            .map(|(_, transform, name, object, _, _, character_limb)| SavedObject {
                id: object.id,
                name: name.as_str().to_string(),
                kind: object.kind,
                position: transform.translation.to_array(),
                rotation: transform.rotation.to_array(),
                scale: transform.scale.to_array(),
                color: object.color,
                anchored: object.anchored,
                character_role: character_limb.map(|limb| limb.role),
            })
            .collect();

        let project = ProjectFile {
            format_version: 2,
            name: state.project_name.clone(),
            objects: saved_objects,
            scripts: scripts.documents.clone(),
        };

        match serde_json::to_string_pretty(&project)
            .map_err(|error| error.to_string())
            .and_then(|json| std::fs::write(&state.project_path, json).map_err(|error| error.to_string())) {
            Ok(()) => state.status = format!("Проект сохранён: {}", state.project_path),
            Err(error) => state.status = format!("Ошибка сохранения: {error}"),
        }
    }

    if load_project {
        match std::fs::read_to_string(&state.project_path)
            .map_err(|error| error.to_string())
            .and_then(|contents| serde_json::from_str::<ProjectFile>(&contents).map_err(|error| error.to_string())) {
            Ok(project) => {
                let old_entities: Vec<Entity> = objects.iter_mut().map(|(entity, _, _, _, _, _, _)| entity).collect();
                for entity in old_entities {
                    commands.entity(entity).despawn();
                }

                let mut first_entity = None;
                let mut highest_id = 0;
                for saved in project.objects {
                    highest_id = highest_id.max(saved.id);
                    let mesh = mesh_for_kind(saved.kind, &mut meshes);
                    let material = materials.add(material_for_color(saved.color));
                    let transform = Transform {
                        translation: Vec3::from_array(saved.position),
                        rotation: Quat::from_array(saved.rotation),
                        scale: Vec3::from_array(saved.scale),
                    };
                    let mut spawned = commands.spawn((
                        Mesh3d(mesh),
                        MeshMaterial3d(material),
                        transform.clone(),
                        Name::new(saved.name),
                        EditorObject {
                            id: saved.id,
                            kind: saved.kind,
                            color: saved.color,
                            anchored: saved.anchored,
                            velocity: Vec3::ZERO,
                        },
                    ));
                    if let Some(role) = saved.character_role {
                        spawned.insert(CharacterLimb { role, base_rotation: transform.rotation });
                    }
                    let entity = spawned.id();
                    if first_entity.is_none() { first_entity = Some(entity); }
                }

                state.selected = first_entity;
                state.next_id = highest_id + 1;
                state.project_name = project.name;
                scripts.documents = project.scripts;
                scripts.selected = if scripts.documents.is_empty() { None } else { Some(0) };
                state.status = format!("Проект загружен: {}", state.project_path);
            }
            Err(error) => state.status = format!("Ошибка открытия: {error}"),
        }
    }
}

fn simulate_scene(
    time: Res<Time>,
    state: Res<EditorState>,
    mut objects: Query<(&mut Transform, &mut EditorObject, Option<&CharacterLimb>)>,
) {
    if !state.playing {
        return;
    }

    let elapsed = time.elapsed_secs();
    let dt = time.delta_secs().min(0.05);

    for (mut transform, mut object, character_limb) in &mut objects {
        if let Some(limb) = character_limb {
            if state.playing {
                let swing = elapsed.sin() * 0.58;
                let angle = match limb.role {
                    LimbRole::LeftArm => swing,
                    LimbRole::RightArm => -swing,
                    LimbRole::LeftLeg => -swing,
                    LimbRole::RightLeg => swing,
                    LimbRole::Torso | LimbRole::Head => 0.0,
                };
                transform.rotation = limb.base_rotation * Quat::from_rotation_x(angle);
            } else {
                transform.rotation = limb.base_rotation;
            }
        }

        if object.anchored {
            continue;
        }

        object.velocity.y -= 9.81 * dt;
        transform.translation += object.velocity * dt;

        let floor_height = transform.scale.y.abs().max(0.1);
        if transform.translation.y < floor_height {
            transform.translation.y = floor_height;
            object.velocity.y = 0.0;
        }
    }
}
