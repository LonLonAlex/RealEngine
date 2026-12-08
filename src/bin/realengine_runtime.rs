#[path = "../game_format.rs"]
mod game_format;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use bevy::{
    image::ImageAddressMode,
    math::Affine2,
    input::mouse::{MouseMotion, MouseWheel},
    prelude::*,
    render::mesh::Indices,
    render::render_asset::RenderAssetUsages,
    render::render_resource::{Extent3d, PrimitiveTopology, TextureDimension, TextureFormat},
    render::texture::{ImagePlugin, ImageSamplerDescriptor},
};
use bevy_egui::{egui, EguiContexts, EguiPlugin};
use game_format::{GameAvatar, GamePackage, GeometryKind};
use mlua::{Lua, MultiValue, Value};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    sync::{Arc, Mutex},
};

const GAME_FOOTER: &[u8; 8] = b"REXGAME1";

#[derive(Component)]
struct RuntimePlayer;

#[derive(Component)]
struct RuntimeAvatarVisual;

#[derive(Component, Clone, Copy)]
struct RuntimeLimb {
    role: u8,
    base_rotation: Quat,
}

#[derive(Resource, Default)]
struct RuntimePlayerState {
    velocity: Vec3,
    grounded: bool,
    walk_phase: f32,
    moving: bool,
}

#[derive(Resource)]
struct RuntimeCameraState {
    yaw: f32,
    pitch: f32,
    distance: f32,
    target_height: f32,
}
impl Default for RuntimeCameraState {
    fn default() -> Self {
        Self { yaw: 0.0, pitch: 0.28, distance: 18.0, target_height: 1.45 }
    }
}

#[derive(Resource, Default)]
struct RuntimeTextureHandles(HashMap<String, Handle<Image>>);

#[derive(Resource)]
struct RuntimeUiState {
    nickname: String,
    started: bool,
    show_settings: bool,
    text_inputs: HashMap<usize, String>,
    last_action: String,
}
impl Default for RuntimeUiState {
    fn default() -> Self {
        Self {
            nickname: "Player".to_string(),
            started: false,
            show_settings: false,
            text_inputs: HashMap::new(),
            last_action: String::new(),
        }
    }
}

#[derive(Resource, Default)]
struct RuntimeScriptCallbacks(Arc<Mutex<HashMap<String, String>>>);

#[derive(Resource, Default)]
struct RuntimeScriptLog {
    lines: Vec<String>,
}

enum RuntimeScriptCommand {
    SpawnPart { name: String, position: Vec3 },
}

fn read_embedded_package() -> Result<GamePackage, String> {
    let path = std::env::current_exe().map_err(|e| format!("Cannot locate this executable: {e}"))?;
    let mut file = File::open(&path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    let file_size = file.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    if file_size < 16 {
        return Err("This executable does not contain a RealEngine game package.".to_string());
    }

    file.seek(SeekFrom::End(-8)).map_err(|e| e.to_string())?;
    let mut footer = [0u8; 8];
    file.read_exact(&mut footer).map_err(|e| e.to_string())?;
    if &footer != GAME_FOOTER {
        return Err("Game package signature was not found. Build this file with RealEngineCompiler.".to_string());
    }

    file.seek(SeekFrom::End(-16)).map_err(|e| e.to_string())?;
    let mut length_bytes = [0u8; 8];
    file.read_exact(&mut length_bytes).map_err(|e| e.to_string())?;
    let payload_len = u64::from_le_bytes(length_bytes);
    if payload_len > 1024 * 1024 * 1024 || payload_len + 16 > file_size {
        return Err("Game package length is invalid or exceeds 1 GiB.".to_string());
    }

    let payload_start = file_size - 16 - payload_len;
    file.seek(SeekFrom::Start(payload_start)).map_err(|e| e.to_string())?;
    let mut payload = vec![0u8; payload_len as usize];
    file.read_exact(&mut payload).map_err(|e| format!("Cannot read game package: {e}"))?;

    let package: GamePackage = serde_json::from_slice(&payload)
        .map_err(|e| format!("Game package is corrupted or unsupported: {e}"))?;
    if package.format_version != 3 {
        return Err(format!("Unsupported game package version: {}. Rebuild this game with the latest compiler.", package.format_version));
    }
    Ok(package)
}

fn mesh_for_kind(kind: GeometryKind, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
    match kind {
        GeometryKind::Block => meshes.add(Cuboid::new(2.0, 2.0, 2.0)),
        GeometryKind::Sphere => meshes.add(Sphere::new(1.0).mesh().uv(32, 18)),
        GeometryKind::Cylinder => meshes.add(Cylinder::new(1.0, 2.0)),
    }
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

fn avatar_obj_index(raw: &str, count: usize) -> Option<usize> {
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

fn parse_avatar_obj(text: &str, bounds_min: Vec3, bounds_max: Vec3) -> Vec<ObjMeshGroup> {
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
                        let position = avatar_obj_index(parts.next().unwrap_or(""), source_positions.len())?;
                        let uv = parts.next().and_then(|value| {
                            if value.is_empty() { None } else { avatar_obj_index(value, source_uvs.len()) }
                        });
                        let normal = parts.next().and_then(|value| {
                            if value.is_empty() { None } else { avatar_obj_index(value, source_normals.len()) }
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
                            uv_index.and_then(|index| source_uvs.get(index).copied())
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

fn parse_avatar_mtl(mtl: &str) -> HashMap<String, ObjMaterialInfo> {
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

fn avatar_material_texture(
    material: &ObjMaterialInfo,
    textures: &HashMap<String, Handle<Image>>,
) -> Option<Handle<Image>> {
    let reference = material.texture_hash.as_deref()?;
    let reference = reference.trim_end_matches(".png")
        .trim_end_matches(".jpg")
        .trim_end_matches(".jpeg")
        .trim_end_matches(".webp");
    textures.iter().find(|(hash, _)| {
        hash.as_str() == reference
            || hash.ends_with(reference)
            || reference.ends_with(hash.as_str())
    }).map(|(_, handle)| handle.clone())
}

fn spawn_runtime_avatar(
    commands: &mut Commands,
    visual: Entity,
    avatar: &GameAvatar,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    textures: &HashMap<String, Handle<Image>>,
) -> Result<usize, String> {
    let groups = parse_avatar_obj(
        &avatar.obj,
        Vec3::from_array(avatar.bounds_min),
        Vec3::from_array(avatar.bounds_max),
    );
    if groups.is_empty() {
        return Err("Avatar OBJ contains no valid triangle groups".to_string());
    }
    let mtl = parse_avatar_mtl(&avatar.mtl);

    for group in &groups {
        let info = mtl.get(&group.material_name).cloned().unwrap_or_default();
        let texture = avatar_material_texture(&info, textures);
        let material = materials.add(StandardMaterial {
            base_color: Color::srgb(
                info.diffuse[0].clamp(0.0, 1.0),
                info.diffuse[1].clamp(0.0, 1.0),
                info.diffuse[2].clamp(0.0, 1.0),
            ),
            base_color_texture: texture,
            perceptual_roughness: 0.82,
            metallic: 0.0,
            alpha_mode: AlphaMode::Blend,
            cull_mode: None,
            ..default()
        });

        let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_indices(Indices::U32(group.indices.clone()))
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, group.positions.clone())
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, group.normals.clone())
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, group.uvs.clone());
        let child = commands.spawn((
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(material),
            Transform::IDENTITY,
            Name::new(format!("Roblox Avatar / {}", group.material_name)),
        )).id();
        commands.entity(child).set_parent(visual);
    }

    Ok(groups.len())
}

fn face_transform(face: i32, half_size: Vec3) -> Transform {
    // Plane3d::default() lies on local XZ. Size it to the actual Roblox
    // part face instead of using a hard-coded 2x2 overlay.
    let margin = 1.003;
    let (translation, rotation, scale) = match face {
        0 => (
            Vec3::new(half_size.x + 0.006, 0.0, 0.0),
            Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2),
            Vec3::new(half_size.y * margin, 1.0, half_size.z * margin),
        ), // Right
        2 => (
            Vec3::new(0.0, 0.0, half_size.z + 0.006),
            Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            Vec3::new(half_size.x * margin, 1.0, half_size.y * margin),
        ), // Back
        3 => (
            Vec3::new(-half_size.x - 0.006, 0.0, 0.0),
            Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            Vec3::new(half_size.y * margin, 1.0, half_size.z * margin),
        ), // Left
        4 => (
            Vec3::new(0.0, 0.0, -half_size.z - 0.006),
            Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
            Vec3::new(half_size.x * margin, 1.0, half_size.y * margin),
        ), // Front
        5 => (
            Vec3::new(0.0, -half_size.y - 0.006, 0.0),
            Quat::from_rotation_x(std::f32::consts::PI),
            Vec3::new(half_size.x * margin, 1.0, half_size.z * margin),
        ), // Bottom
        _ => (
            Vec3::new(0.0, half_size.y + 0.006, 0.0),
            Quat::IDENTITY,
            Vec3::new(half_size.x * margin, 1.0, half_size.z * margin),
        ), // Top
    };
    Transform { translation, rotation, scale }
}

fn sample_gray(
    image: Option<&image::RgbaImage>,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    fallback: u8,
) -> u8 {
    let Some(image) = image else {
        return fallback;
    };
    if image.width() == 0 || image.height() == 0 || width == 0 || height == 0 {
        return fallback;
    }
    let sx = ((x as u64 * image.width() as u64) / width as u64)
        .min(image.width().saturating_sub(1) as u64) as u32;
    let sy = ((y as u64 * image.height() as u64) / height as u64)
        .min(image.height().saturating_sub(1) as u64) as u32;
    image.get_pixel(sx, sy)[0]
}

fn make_metallic_roughness_image(
    roughness: Option<&image::RgbaImage>,
    metalness: Option<&image::RgbaImage>,
) -> Option<Image> {
    let source = roughness.or(metalness)?;
    let width = source.width().min(2048).max(1);
    let height = source.height().min(2048).max(1);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);

    for y in 0..height {
        for x in 0..width {
            // Bevy/glTF convention: G = roughness, B = metallic.
            let rough = sample_gray(roughness, x, y, width, height, 255);
            let metal = sample_gray(metalness, x, y, width, height, 0);
            rgba.extend_from_slice(&[255, rough, metal, 255]);
        }
    }

    Some(Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8Unorm,
        default(),
    ))
}

fn face_uv_scale(texture: &game_format::GameTexture, half_size: Vec3) -> Vec2 {
    if !texture.tiled {
        return Vec2::ONE;
    }

    let (width, height) = match texture.face {
        0 | 3 => (half_size.z * 2.0, half_size.y * 2.0), // Right / Left
        2 | 4 => (half_size.x * 2.0, half_size.y * 2.0), // Back / Front
        _ => (half_size.x * 2.0, half_size.z * 2.0),     // Top / Bottom
    };

    Vec2::new(
        (width / texture.studs_per_tile_u.max(0.01)).max(0.01),
        (height / texture.studs_per_tile_v.max(0.01)).max(0.01),
    )
}

fn setup_game(
    mut commands: Commands,
    package: Res<GamePackage>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut texture_handles: ResMut<RuntimeTextureHandles>,
    mut camera_state: ResMut<RuntimeCameraState>,
) {
    commands.spawn((
        DirectionalLight {
            illuminance: 18_000.0,
            shadows_enabled: false,
            ..default()
        },
        Transform::from_xyz(8.0, 20.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    let floor_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.16, 0.18, 0.21),
        perceptual_roughness: 1.0,
        ..default()
    });
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(512.0, 512.0))),
        MeshMaterial3d(floor_material),
        Transform::from_xyz(0.0, -0.08, 0.0),
        Name::new("Runtime fallback ground"),
    ));

    // Decode every image once. Keep CPU pixels for packing Roblox's separate
    // roughness/metalness maps, while sharing sRGB handles for color and GUI maps.
    let mut decoded_images = HashMap::<String, image::RgbaImage>::new();
    for (asset_id, encoded) in &package.embedded_textures {
        let Ok(bytes) = BASE64.decode(encoded) else { continue; };
        let Ok(decoded) = image::load_from_memory(&bytes) else { continue; };
        let rgba = decoded.thumbnail(2048, 2048).to_rgba8();
        let texture = images.add(Image::new(
            Extent3d {
                width: rgba.width(),
                height: rgba.height(),
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            rgba.clone().into_raw(),
            TextureFormat::Rgba8UnormSrgb,
            default(),
        ));
        texture_handles.0.insert(asset_id.clone(), texture);
        decoded_images.insert(asset_id.clone(), rgba);
    }

    let mut metallic_roughness_cache =
        HashMap::<(Option<String>, Option<String>), Handle<Image>>::new();

    let mut mesh_cache = HashMap::<u8, Handle<Mesh>>::new();
    let mut material_cache = HashMap::<
        ([u8; 4], Option<String>, Option<String>, Option<String>),
        Handle<StandardMaterial>,
    >::new();
    let mut decal_material_cache =
        HashMap::<(String, u32, u32, [u8; 4], u8), Handle<StandardMaterial>>::new();
    let decal_mesh = meshes.add(Plane3d::default().mesh().size(2.0, 2.0));

    for object in &package.objects {
        let geometry_key = match object.geometry {
            GeometryKind::Block => 0,
            GeometryKind::Sphere => 1,
            GeometryKind::Cylinder => 2,
        };
        let mesh = mesh_cache
            .entry(geometry_key)
            .or_insert_with(|| mesh_for_kind(object.geometry, &mut meshes))
            .clone();

        let color_key = object.color.map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8);
        let texture_key = object.texture_asset_id.clone();
        let normal_key = object.normal_texture_id.clone();
        let roughness_key = object.roughness_texture_id.clone();
        let metalness_key = object.metalness_texture_id.clone();
        let material_key = (
            color_key,
            texture_key.clone(),
            roughness_key.clone(),
            metalness_key.clone(),
        );
        let material = if let Some(existing) = material_cache.get(&material_key) {
            existing.clone()
        } else {
            let mut material = StandardMaterial {
                base_color: Color::srgba(
                    object.color[0],
                    object.color[1],
                    object.color[2],
                    object.color[3],
                ),
                perceptual_roughness: if roughness_key.is_some() { 1.0 } else { 0.72 },
                metallic: if metalness_key.is_some() { 1.0 } else { 0.0 },
                alpha_mode: if object.transparency > 0.0 { AlphaMode::Blend } else { AlphaMode::Opaque },
                ..default()
            };
            if let Some(asset_id) = texture_key.as_ref() {
                if let Some(texture) = texture_handles.0.get(asset_id) {
                    material.base_color_texture = Some(texture.clone());
                }
            }
            if roughness_key.is_some() || metalness_key.is_some() {
                let map_key = (roughness_key.clone(), metalness_key.clone());
                let packed = if let Some(existing) = metallic_roughness_cache.get(&map_key) {
                    Some(existing.clone())
                } else {
                    let roughness = roughness_key.as_ref().and_then(|id| decoded_images.get(id));
                    let metalness = metalness_key.as_ref().and_then(|id| decoded_images.get(id));
                    make_metallic_roughness_image(roughness, metalness).map(|packed_image| {
                        let handle = images.add(packed_image);
                        metallic_roughness_cache.insert(map_key, handle.clone());
                        handle
                    })
                };
                material.metallic_roughness_texture = packed;
            }
            // Normal maps are downloaded and embedded, but the current primitive
            // and proxy meshes do not yet carry generated tangent vectors.
            let _normal_map_is_embedded = normal_key;
            let handle = materials.add(material);
            material_cache.insert(material_key, handle.clone());
            handle
        };

        let entity = commands.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(material),
            Transform {
                translation: Vec3::from_array(object.position),
                rotation: Quat::from_array(object.rotation),
                scale: Vec3::from_array(object.half_size),
            },
            Name::new(object.name.clone()),
        )).id();

        let part_half_size = Vec3::from_array(object.half_size);
        for face_texture in &object.face_textures {
            if let Some(texture) = texture_handles.0.get(&face_texture.asset_id) {
                let uv_scale = face_uv_scale(face_texture, part_half_size);
                let tint = face_texture.color.map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8);
                let alpha = ((1.0 - face_texture.transparency.clamp(0.0, 1.0)) * 255.0).round() as u8;
                let cache_key = (
                    face_texture.asset_id.clone(),
                    uv_scale.x.to_bits(),
                    uv_scale.y.to_bits(),
                    tint,
                    alpha,
                );
                let decal_material = if let Some(existing) = decal_material_cache.get(&cache_key) {
                    existing.clone()
                } else {
                    let handle = materials.add(StandardMaterial {
                        base_color: Color::srgba(
                            face_texture.color[0],
                            face_texture.color[1],
                            face_texture.color[2],
                            1.0 - face_texture.transparency.clamp(0.0, 1.0),
                        ),
                        base_color_texture: Some(texture.clone()),
                        uv_transform: Affine2::from_scale(uv_scale),
                        alpha_mode: AlphaMode::Blend,
                        unlit: true,
                        cull_mode: None,
                        ..default()
                    });
                    decal_material_cache.insert(cache_key, handle.clone());
                    handle
                };
                let decal = commands.spawn((
                    Mesh3d(decal_mesh.clone()),
                    MeshMaterial3d(decal_material),
                    face_transform(face_texture.face, part_half_size),
                    Name::new(format!("Texture {} / {}", object.name, face_texture.asset_id)),
                )).id();
                commands.entity(decal).set_parent(entity);
            }
        }
    }

    let spawn = package.objects.iter()
        .find(|object| object.spawn_location)
        .map(|object| Vec3::from_array(object.position) + Vec3::Y * 0.25)
        .unwrap_or(Vec3::new(0.0, 0.25, 0.0));

    // Basic articulated fallback R6 body. It is always present, so the player is not invisible.
    let player = commands.spawn((
        RuntimePlayer,
        Transform::from_translation(spawn),
        Name::new("Player"),
    )).id();

    let mut avatar_loaded = false;
    if let Some(avatar) = package.avatar.as_ref() {
        let visual = commands.spawn((
            RuntimeAvatarVisual,
            Transform::IDENTITY,
            Name::new("Roblox Avatar Visual"),
        )).id();
        commands.entity(visual).set_parent(player);
        match spawn_runtime_avatar(
            &mut commands,
            visual,
            avatar,
            &mut meshes,
            &mut materials,
            &texture_handles.0,
        ) {
            Ok(groups) => {
                avatar_loaded = true;
                println!("Loaded Roblox avatar @{}: {} mesh groups.", avatar.username, groups);
            }
            Err(error) => {
                eprintln!("Could not render Roblox avatar @{}: {error}. Using fallback R6.", avatar.username);
                commands.entity(visual).despawn_recursive();
            }
        }
    }

    if avatar_loaded {
        // Avatar 3D is a static OBJ mesh with accessories; the runtime adds a small
        // procedural body bob, but Roblox's original skeleton animations are not included.
    } else {
        let limb_specs = [
            (0u8, Vec3::new(0.0, 1.55, 0.0), Vec3::new(0.72, 0.88, 0.40), [0.16, 0.42, 0.82, 1.0], false),
            (1u8, Vec3::new(0.0, 2.48, 0.0), Vec3::splat(0.38), [0.88, 0.68, 0.52, 1.0], true),
            (2u8, Vec3::new(-0.55, 1.55, 0.0), Vec3::new(0.25, 0.82, 0.25), [0.88, 0.68, 0.52, 1.0], false),
            (3u8, Vec3::new(0.55, 1.55, 0.0), Vec3::new(0.25, 0.82, 0.25), [0.88, 0.68, 0.52, 1.0], false),
            (4u8, Vec3::new(-0.22, 0.55, 0.0), Vec3::new(0.29, 0.70, 0.29), [0.12, 0.18, 0.30, 1.0], false),
            (5u8, Vec3::new(0.22, 0.55, 0.0), Vec3::new(0.29, 0.70, 0.29), [0.12, 0.18, 0.30, 1.0], false),
        ];

        for (role, position, size, color, is_head) in limb_specs {
            let mesh = if is_head {
                meshes.add(Sphere::new(1.0).mesh().uv(24, 16))
            } else {
                meshes.add(Cuboid::new(2.0, 2.0, 2.0))
            };
            let material = materials.add(StandardMaterial { base_color: Color::srgb(color[0], color[1], color[2]), ..default() });
            let limb = commands.spawn((
                Mesh3d(mesh),
                MeshMaterial3d(material),
                Transform { translation: position, rotation: Quat::IDENTITY, scale: if is_head { size } else { size * 0.5 } },
                RuntimeLimb { role, base_rotation: Quat::IDENTITY },
                Name::new(format!("Player limb {role}")),
            )).id();
            commands.entity(limb).set_parent(player);
        }
    }

    let camera_height = if avatar_loaded { 2.7 } else { 1.45 };
    camera_state.target_height = camera_height;
    let camera_target = spawn + Vec3::Y * camera_height;
    commands.spawn((
        Camera3d::default(),
        Transform::from_translation(camera_target + Vec3::new(0.0, 7.0, 18.0))
            .looking_at(camera_target, Vec3::Y),
    ));
}

fn execute_luau_scripts(
    mut commands: Commands,
    package: Res<GamePackage>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    callbacks: Res<RuntimeScriptCallbacks>,
    mut log: ResMut<RuntimeScriptLog>,
) {
    if let Ok(mut map) = callbacks.0.lock() {
        map.clear();
    }
    if package.scripts.is_empty() {
        return;
    }

    let queue = Arc::new(Mutex::new(Vec::<RuntimeScriptCommand>::new()));
    let lua = Lua::new();

    let setup: Result<(), mlua::Error> = (|| {
        let output = Arc::new(Mutex::new(Vec::<String>::new()));
        let print_target = Arc::clone(&output);
        let print_fn = lua.create_function(move |_, values: MultiValue| {
            let line = values.iter().map(|value| match value {
                Value::String(text) => text.to_string_lossy().to_string(),
                Value::Nil => "nil".to_string(),
                other => format!("{other:?}"),
            }).collect::<Vec<_>>().join("\t");
            if let Ok(mut lines) = print_target.lock() { lines.push(line); }
            Ok(())
        })?;
        lua.globals().set("print", print_fn)?;

        let warn_target = Arc::clone(&output);
        let warn_fn = lua.create_function(move |_, text: String| {
            if let Ok(mut lines) = warn_target.lock() { lines.push(format!("WARN: {text}")); }
            Ok(())
        })?;
        lua.globals().set("warn", warn_fn)?;

        let callback_map = Arc::clone(&callbacks.0);
        let on_button_click = lua.create_function(move |_, (button_name, source): (String, String)| {
            if let Ok(mut handlers) = callback_map.lock() {
                handlers.insert(button_name, source);
            }
            Ok(())
        })?;
        lua.globals().set("on_button_click", on_button_click)?;

        let spawn_queue = Arc::clone(&queue);
        let spawn_part = lua.create_function(move |_, (name, x, y, z): (String, f64, f64, f64)| {
            if let Ok(mut items) = spawn_queue.lock() {
                items.push(RuntimeScriptCommand::SpawnPart {
                    name,
                    position: Vec3::new(x as f32, y as f32, z as f32),
                });
            }
            Ok(())
        })?;
        lua.globals().set("spawn_part", spawn_part.clone())?;
        let workspace = lua.create_table()?;
        workspace.set("spawn_part", spawn_part)?;
        lua.globals().set("workspace", workspace)?;

        // Do not fake task.wait/task.spawn synchronously: doing so would turn
        // common Roblox while-wait loops into an infinite startup loop.
        for script in package.scripts.iter().filter(|script| script.class_name != "ModuleScript") {
            match lua.load(&script.source).set_name(&script.name).exec() {
                Ok(()) => log.lines.push(format!("✓ Luau: {} ({})", script.name, script.class_name)),
                Err(error) => log.lines.push(format!("✕ Luau: {} — {error}", script.name)),
            }
        }

        if let Ok(lines) = output.lock() {
            for line in lines.iter() { log.lines.push(format!("> {line}")); }
        }
        Ok(())
    })();

    if let Err(error) = setup {
        log.lines.push(format!("Luau runtime initialization failed: {error}"));
    }

    if let Ok(mut pending) = queue.lock() {
        for command in std::mem::take(&mut *pending) {
            match command {
                RuntimeScriptCommand::SpawnPart { name, position } => {
                    let material = materials.add(StandardMaterial {
                        base_color: Color::srgb(0.25, 0.62, 0.9),
                        ..default()
                    });
                    commands.spawn((
                        Mesh3d(meshes.add(Cuboid::new(2.0, 2.0, 2.0))),
                        MeshMaterial3d(material),
                        Transform::from_translation(position),
                        Name::new(name),
                    ));
                }
            }
        }
    }

    if package.scripts.iter().any(|script| script.class_name == "ModuleScript") {
        log.lines.push("ModuleScript files are embedded but are not executed automatically; require()/Roblox module resolution is not implemented.".to_string());
    }
    if log.lines.len() > 80 {
        let excess = log.lines.len() - 80;
        log.lines.drain(0..excess);
    }
}

fn player_input(
    time: Res<Time>,
    keyboard: Res<ButtonInput<KeyCode>>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    mut mouse_motion: EventReader<MouseMotion>,
    mut mouse_wheel: EventReader<MouseWheel>,
    mut contexts: EguiContexts,
    ui_state: Res<RuntimeUiState>,
    mut player_state: ResMut<RuntimePlayerState>,
    mut camera_state: ResMut<RuntimeCameraState>,
    mut players: Query<&mut Transform, With<RuntimePlayer>>,
    mut cameras: Query<&mut Transform, (With<Camera3d>, Without<RuntimePlayer>)>,
) {
    if !ui_state.started {
        for _ in mouse_motion.read() {}
        for _ in mouse_wheel.read() {}
        return;
    }

    let ctx = contexts.ctx_mut();
    let pointer_over_ui = ctx.is_pointer_over_area();
    let keyboard_over_ui = ctx.wants_keyboard_input();

    let mut mouse_delta = Vec2::ZERO;
    for event in mouse_motion.read() { mouse_delta += event.delta; }
    if mouse_buttons.pressed(MouseButton::Right) && !pointer_over_ui {
        camera_state.yaw -= mouse_delta.x * 0.005;
        camera_state.pitch = (camera_state.pitch + mouse_delta.y * 0.005).clamp(-0.20, 1.15);
    }
    for event in mouse_wheel.read() {
        if !pointer_over_ui {
            camera_state.distance = (camera_state.distance * (-event.y * 0.12).exp()).clamp(3.0, 75.0);
        }
    }

    let Some(mut player) = players.iter_mut().next() else { return; };
    let dt = time.delta_secs().min(0.05);

    if !keyboard_over_ui {
        let forward = Vec3::new(-camera_state.yaw.sin(), 0.0, -camera_state.yaw.cos());
        let right = Vec3::new(camera_state.yaw.cos(), 0.0, -camera_state.yaw.sin());
        let mut direction = Vec3::ZERO;
        if keyboard.pressed(KeyCode::KeyW) { direction += forward; }
        if keyboard.pressed(KeyCode::KeyS) { direction -= forward; }
        if keyboard.pressed(KeyCode::KeyD) { direction += right; }
        if keyboard.pressed(KeyCode::KeyA) { direction -= right; }

        player_state.moving = direction.length_squared() > 0.001;
        if player_state.moving {
            direction = direction.normalize();
            let speed = if keyboard.pressed(KeyCode::ShiftLeft) || keyboard.pressed(KeyCode::ShiftRight) { 10.5 } else { 6.5 };
            player.translation += direction * speed * dt;
            player.rotation = Quat::from_rotation_y(direction.x.atan2(direction.z));
            player_state.walk_phase += dt * speed * 1.45;
        }

        if keyboard.just_pressed(KeyCode::Space) && player_state.grounded {
            player_state.velocity.y = 8.0;
            player_state.grounded = false;
        }
    }

    player_state.velocity.y -= 24.0 * dt;
    player.translation.y += player_state.velocity.y * dt;
    if player.translation.y <= 0.25 {
        player.translation.y = 0.25;
        player_state.velocity.y = 0.0;
        player_state.grounded = true;
    }

    let target = player.translation + Vec3::Y * camera_state.target_height;
    let cos_pitch = camera_state.pitch.cos();
    let camera_offset = Vec3::new(
        camera_state.yaw.sin() * cos_pitch,
        camera_state.pitch.sin(),
        camera_state.yaw.cos() * cos_pitch,
    ) * camera_state.distance;
    let desired_camera = target + camera_offset;
    for mut camera in &mut cameras {
        camera.translation = camera.translation.lerp(desired_camera, (dt * 8.0).clamp(0.0, 1.0));
        camera.look_at(target, Vec3::Y);
    }
}

fn animate_player(
    state: Res<RuntimePlayerState>,
    mut limbs: Query<(&mut Transform, &RuntimeLimb), Without<RuntimeAvatarVisual>>,
    mut avatar_visuals: Query<
        &mut Transform,
        (With<RuntimeAvatarVisual>, Without<RuntimeLimb>),
    >,
) {
    let swing = state.walk_phase.sin() * 0.55;
    for (mut transform, limb) in &mut limbs {
        let angle = match limb.role {
            2 => swing,
            3 => -swing,
            4 => -swing,
            5 => swing,
            _ => 0.0,
        };
        transform.rotation = limb.base_rotation * Quat::from_rotation_x(if state.moving { angle } else { 0.0 });
    }

    for mut transform in &mut avatar_visuals {
        transform.translation.y = if state.moving {
            (state.walk_phase * 2.0).sin().abs() * 0.035
        } else {
            0.0
        };
        transform.rotation = if state.moving {
            Quat::from_rotation_z((state.walk_phase * 2.0).sin() * 0.012)
        } else {
            Quat::IDENTITY
        };
    }
}

fn egui_color(color: [f32; 4], opacity: f32) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(
        (color[0].clamp(0.0, 1.0) * 255.0) as u8,
        (color[1].clamp(0.0, 1.0) * 255.0) as u8,
        (color[2].clamp(0.0, 1.0) * 255.0) as u8,
        (color[3].clamp(0.0, 1.0) * opacity.clamp(0.0, 1.0) * 255.0) as u8,
    )
}

fn gui_size(element: &game_format::GameGuiElement, parent: egui::Rect) -> egui::Vec2 {
    let parent_size = parent.size();
    egui::vec2(
        (element.size[0] * parent_size.x + element.size[1]).max(0.0),
        (element.size[2] * parent_size.y + element.size[3]).max(0.0),
    )
}

fn gui_rect(element: &game_format::GameGuiElement, parent: egui::Rect) -> egui::Rect {
    let size = gui_size(element, parent);
    let x = parent.left() + element.position[0] * parent.width() + element.position[1] - element.anchor_point[0] * size.x;
    let y = parent.top() + element.position[2] * parent.height() + element.position[3] - element.anchor_point[1] * size.y;
    egui::Rect::from_min_size(egui::pos2(x, y), size)
}

fn gui_content_rect(rect: egui::Rect, element: &game_format::GameGuiElement) -> egui::Rect {
    let left = element.padding[0] * rect.width() + element.padding[1];
    let top = element.padding[2] * rect.height() + element.padding[3];
    let right = element.padding[4] * rect.width() + element.padding[5];
    let bottom = element.padding[6] * rect.height() + element.padding[7];
    egui::Rect::from_min_max(
        egui::pos2(rect.left() + left, rect.top() + top),
        egui::pos2((rect.right() - right).max(rect.left() + left), (rect.bottom() - bottom).max(rect.top() + top)),
    )
}


fn run_luau_button_callback(source: &str, script_log: &mut RuntimeScriptLog) {
    let lua = Lua::new();
    let output = Arc::new(Mutex::new(Vec::<String>::new()));

    let print_target = Arc::clone(&output);
    let print_fn = match lua.create_function(move |_, values: MultiValue| {
        let line = values.iter().map(|value| match value {
            Value::String(text) => text.to_string_lossy().to_string(),
            Value::Nil => "nil".to_string(),
            other => format!("{other:?}"),
        }).collect::<Vec<_>>().join("\\t");
        if let Ok(mut lines) = print_target.lock() {
            lines.push(line);
        }
        Ok(())
    }) {
        Ok(function) => function,
        Err(error) => {
            script_log.lines.push(format!("Button callback setup failed: {error}"));
            return;
        }
    };
    if let Err(error) = lua.globals().set("print", print_fn) {
        script_log.lines.push(format!("Button callback setup failed: {error}"));
        return;
    }

    let result = lua.load(source).set_name("GUI button callback").exec();
    if let Ok(lines) = output.lock() {
        for line in lines.iter() {
            script_log.lines.push(format!("> {line}"));
        }
    }
    match result {
        Ok(()) => script_log.lines.push("✓ GUI button callback executed".to_string()),
        Err(error) => script_log.lines.push(format!("✕ GUI button callback: {error}")),
    }
    if script_log.lines.len() > 80 {
        let excess = script_log.lines.len() - 80;
        script_log.lines.drain(0..excess);
    }
}

fn game_gui(
    mut contexts: EguiContexts,
    package: Res<GamePackage>,
    textures: Res<RuntimeTextureHandles>,
    mut ui_state: ResMut<RuntimeUiState>,
    mut camera_state: ResMut<RuntimeCameraState>,
    callbacks: Res<RuntimeScriptCallbacks>,
    mut script_log: ResMut<RuntimeScriptLog>,
    keyboard: Res<ButtonInput<KeyCode>>,
) {
    if ui_state.started && keyboard.just_pressed(KeyCode::F1) {
        ui_state.show_settings = !ui_state.show_settings;
    }

    let texture_ids: HashMap<String, egui::TextureId> = textures.0
        .iter()
        .map(|(asset_id, handle)| (asset_id.clone(), contexts.add_image(handle.clone())))
        .collect();

    let ctx = contexts.ctx_mut();
    let screen = ctx.screen_rect();

    if !ui_state.started {
        if ui_state.nickname == "Player" {
            if let Some(avatar) = package.avatar.as_ref() {
                ui_state.nickname = avatar.username.clone();
            }
        }
        egui::Area::new(egui::Id::new("runtime_start_screen"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Frame::window(ui.style()).show(ui, |ui| {
                    ui.set_min_width(360.0);
                    ui.heading(&package.title);
                    ui.label("Введите имя игрока");
                    ui.add(
                        egui::TextEdit::singleline(&mut ui_state.nickname)
                            .desired_width(330.0)
                            .hint_text("Player"),
                    );
                    ui.add_space(8.0);
                    if ui.button("▶ Играть").clicked() {
                        if ui_state.nickname.trim().is_empty() {
                            ui_state.nickname = "Player".to_string();
                        }
                        ui_state.started = true;
                    }
                    ui.small("F1 — настройки после запуска");
                });
            });
        if !ui_state.started {
            return;
        }
    }

    if ui_state.show_settings {
        egui::Window::new("Game settings")
            .default_pos(egui::pos2(16.0, 48.0))
            .resizable(false)
            .show(ctx, |ui| {
                ui.label("Player nickname");
                ui.text_edit_singleline(&mut ui_state.nickname);
                ui.separator();
                ui.label("Camera distance");
                ui.add(egui::Slider::new(&mut camera_state.distance, 3.0..=75.0).suffix(" studs"));
                ui.small("Mouse wheel also changes camera distance. Right mouse button rotates the camera.");
                ui.separator();
                ui.label("Luau output");
                egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                    for line in &script_log.lines {
                        ui.monospace(line);
                    }
                });
                if !ui_state.last_action.is_empty() {
                    ui.separator();
                    ui.label(&ui_state.last_action);
                }
            });
    }

    egui::Area::new(egui::Id::new("runtime_hint"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(screen.right() - 190.0, 12.0))
        .show(ctx, |ui| {
            egui::Frame::window(ui.style()).show(ui, |ui| {
                ui.label(format!("Player: {}", if ui_state.nickname.trim().is_empty() { "Player" } else { ui_state.nickname.trim() }));
                ui.small("F1 — Settings");
            });
        });

    if package.gui.is_empty() {
        return;
    }

    let mut children_by_parent = vec![Vec::<usize>::new(); package.gui.len()];
    for (child_index, element) in package.gui.iter().enumerate() {
        if let Some(parent_index) = element.parent_index {
            if let Some(children) = children_by_parent.get_mut(parent_index) {
                children.push(child_index);
            }
        }
    }

    let mut rectangles = vec![screen; package.gui.len()];
    let mut active = vec![false; package.gui.len()];
    let mut layout_rects = vec![None::<egui::Rect>; package.gui.len()];

    for (index, element) in package.gui.iter().enumerate() {
        if element.is_screen_gui {
            rectangles[index] = screen;
            active[index] = element.enabled;
        } else {
            let outer_parent = element.parent_index
                .and_then(|parent| rectangles.get(parent).copied())
                .unwrap_or(screen);
            let parent_content = element.parent_index
                .and_then(|parent| package.gui.get(parent).map(|p| gui_content_rect(outer_parent, p)))
                .unwrap_or(screen);
            let parent_active = element.parent_index
                .map(|parent| active.get(parent).copied().unwrap_or(true))
                .unwrap_or(true);
            let visible = parent_active && element.visible && parent_content.is_positive();
            rectangles[index] = layout_rects[index].unwrap_or_else(|| gui_rect(element, parent_content));
            active[index] = visible;
        }

        // UIListLayout overrides direct children's Position with sequential layout,
        // keeping UDim2 sizing and parent UIPadding intact.
        if element.layout_mode == 1 || element.layout_mode == 2 {
            let parent_content = gui_content_rect(rectangles[index], element);
            let mut children = children_by_parent[index].clone();
            children.sort_by_key(|child| (package.gui[*child].layout_order, *child));
            let sizes: Vec<egui::Vec2> = children
                .iter()
                .map(|child| gui_size(&package.gui[*child], parent_content))
                .collect();
            let gap = element.layout_padding[0] * if element.layout_mode == 1 {
                parent_content.height()
            } else {
                parent_content.width()
            } + element.layout_padding[1];
            if element.layout_mode == 1 {
                let total = sizes.iter().map(|size| size.y).sum::<f32>()
                    + gap * children.len().saturating_sub(1) as f32;
                let start_y = parent_content.top() + match element.layout_vertical_alignment {
                    1 => (parent_content.height() - total) * 0.5,
                    2 => parent_content.height() - total,
                    _ => 0.0,
                };
                let mut cursor_y = start_y;
                for (child, size) in children.iter().zip(sizes.iter()) {
                    let x = parent_content.left() + match element.layout_horizontal_alignment {
                        1 => (parent_content.width() - size.x) * 0.5,
                        2 => parent_content.width() - size.x,
                        _ => 0.0,
                    };
                    layout_rects[*child] = Some(egui::Rect::from_min_size(
                        egui::pos2(x, cursor_y),
                        *size,
                    ));
                    cursor_y += size.y + gap;
                }
            } else {
                let total = sizes.iter().map(|size| size.x).sum::<f32>()
                    + gap * children.len().saturating_sub(1) as f32;
                let start_x = parent_content.left() + match element.layout_horizontal_alignment {
                    1 => (parent_content.width() - total) * 0.5,
                    2 => parent_content.width() - total,
                    _ => 0.0,
                };
                let mut cursor_x = start_x;
                for (child, size) in children.iter().zip(sizes.iter()) {
                    let y = parent_content.top() + match element.layout_vertical_alignment {
                        1 => (parent_content.height() - size.y) * 0.5,
                        2 => parent_content.height() - size.y,
                        _ => 0.0,
                    };
                    layout_rects[*child] = Some(egui::Rect::from_min_size(
                        egui::pos2(cursor_x, y),
                        *size,
                    ));
                    cursor_x += size.x + gap;
                }
            }
        }
    }

    let depths: Vec<usize> = package.gui.iter().map(|element| {
        let mut depth = 0usize;
        let mut parent = element.parent_index;
        while let Some(parent_index) = parent {
            depth += 1;
            if depth > package.gui.len() {
                break;
            }
            parent = package.gui.get(parent_index).and_then(|parent| parent.parent_index);
        }
        depth
    }).collect();

    let mut draw_order: Vec<usize> = (0..package.gui.len()).collect();
    // Render ancestors before descendants; within a hierarchy respect ZIndex.
    draw_order.sort_by_key(|index| (
        package.gui[*index].display_order,
        depths[*index],
        package.gui[*index].z_index,
        *index
    ));

    egui::Area::new(egui::Id::new("roblox_screen_gui"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            ui.set_max_size(screen.size());
            ui.set_clip_rect(screen);

            for index in draw_order {
                let element = &package.gui[index];
                if element.is_screen_gui || !active[index] {
                    continue;
                }
                let rect = rectangles[index].intersect(screen);
                if !rect.is_positive() {
                    continue;
                }

                let is_button = matches!(element.class_name.as_str(), "TextButton" | "ImageButton");
                let is_text_box = element.class_name == "TextBox";
                let response = ui.interact(
                    rect,
                    egui::Id::new(("roblox_gui_element", index)),
                    if is_button { egui::Sense::click() } else { egui::Sense::hover() },
                );
                if element.background_transparency < 1.0 {
                    let mut fill = egui_color(element.background_color, 1.0 - element.background_transparency);
                    if is_button && response.hovered() {
                        fill = egui_color(element.background_color, (1.0 - element.background_transparency) * 0.82);
                    }
                    let rounding = (element.corner_radius[0] * rect.width().min(rect.height())
                        + element.corner_radius[1])
                        .clamp(0.0, rect.width().min(rect.height()) * 0.5);
                    ui.painter().rect_filled(rect, rounding, fill);
                }

                if element.border_size > 0.0 {
                    let border = egui_color(element.border_color, 0.85);
                    let width = element.border_size.clamp(0.5, 6.0);
                    let painter = ui.painter();
                    painter.line_segment([rect.left_top(), rect.right_top()], egui::Stroke::new(width, border));
                    painter.line_segment([rect.right_top(), rect.right_bottom()], egui::Stroke::new(width, border));
                    painter.line_segment([rect.right_bottom(), rect.left_bottom()], egui::Stroke::new(width, border));
                    painter.line_segment([rect.left_bottom(), rect.left_top()], egui::Stroke::new(width, border));
                }

                if let Some(asset_id) = element.image_asset_id.as_ref() {
                    if let Some(texture) = texture_ids.get(asset_id) {
                        ui.painter().image(
                            *texture,
                            rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui_color([1.0, 1.0, 1.0, 1.0], 1.0 - element.image_transparency),
                        );
                    }
                }

                if is_text_box {
                    let value = ui_state.text_inputs.entry(index).or_insert_with(|| element.text.clone());
                    let edit_rect = rect.shrink(4.0);
                    ui.put(edit_rect, egui::TextEdit::singleline(value).desired_width(edit_rect.width()));
                } else if !element.text.is_empty() {
                    let text_color = egui_color(element.text_color, 1.0 - element.text_transparency);
                    let wrap_width = (rect.width() - 10.0).max(8.0);
                    let mut font_size = element.text_size.clamp(6.0, 128.0);

                    if element.text_scaled {
                        let probe = ui.painter().layout_no_wrap(
                            element.text.clone(),
                            egui::FontId::proportional(font_size),
                            text_color,
                        );
                        let horizontal_fit = wrap_width / probe.size().x.max(1.0);
                        let vertical_fit = (rect.height() - 8.0).max(8.0) / probe.size().y.max(1.0);
                        font_size = (font_size * horizontal_fit.min(vertical_fit)).clamp(6.0, 128.0);
                    }

                    let font = egui::FontId::proportional(font_size);
                    let galley = if element.text_wrapped {
                        ui.painter().layout(element.text.clone(), font, text_color, wrap_width)
                    } else {
                        ui.painter().layout_no_wrap(element.text.clone(), font, text_color)
                    };
                    let text_size = galley.size();
                    let x = match element.text_x_alignment {
                        1 => rect.center().x - text_size.x * 0.5,
                        2 => rect.right() - 5.0 - text_size.x,
                        _ => rect.left() + 5.0,
                    };
                    let y = match element.text_y_alignment {
                        0 => rect.top() + 5.0,
                        2 => rect.bottom() - 5.0 - text_size.y,
                        _ => rect.center().y - text_size.y * 0.5,
                    };
                    ui.painter().galley(egui::pos2(x, y), galley, text_color);
                }

                if is_button && response.clicked() {
                    ui_state.last_action = format!("Button pressed: {}", element.name);
                    let callback = callbacks.0.lock()
                        .ok()
                        .and_then(|handlers| handlers.get(&element.name).cloned());
                    if let Some(source) = callback {
                        run_luau_button_callback(&source, &mut script_log);
                    }
                }
            }
        });
}

fn main() {
    let package = match read_embedded_package() {
        Ok(package) => package,
        Err(error) => {
            eprintln!("RealEngine Runtime: {error}");
            eprintln!("This EXE is a runtime template. Build a game with RealEngineCompiler.exe.");
            std::process::exit(1);
        }
    };

    let title = package.title.clone();
    println!(
        "Starting '{}': {} objects, {} GUI elements, {} Luau scripts, {} embedded textures.",
        title,
        package.objects.len(),
        package.gui.len(),
        package.scripts.len(),
        package.embedded_textures.len()
    );

    App::new()
        .insert_resource(ClearColor(Color::srgb(0.48, 0.68, 0.88)))
        .insert_resource(AmbientLight {
            color: Color::WHITE,
            brightness: 350.0,
        })
        .insert_resource(package)
        .init_resource::<RuntimePlayerState>()
        .init_resource::<RuntimeCameraState>()
        .init_resource::<RuntimeUiState>()
        .init_resource::<RuntimeTextureHandles>()
        .init_resource::<RuntimeScriptCallbacks>()
        .init_resource::<RuntimeScriptLog>()
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title,
                        resolution: (1280.0_f32, 720.0_f32).into(),
                        resizable: true,
                        ..default()
                    }),
                    ..default()
                })
                .set(ImagePlugin {
                    default_sampler: ImageSamplerDescriptor {
                        address_mode_u: ImageAddressMode::Repeat,
                        address_mode_v: ImageAddressMode::Repeat,
                        ..ImageSamplerDescriptor::linear()
                    },
                }),
        )
        .add_plugins(EguiPlugin)
        .add_systems(Startup, (setup_game, execute_luau_scripts).chain())
        .add_systems(Update, (player_input, animate_player, game_gui).chain())
        .run();
}
