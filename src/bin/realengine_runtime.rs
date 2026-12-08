#[path = "../game_format.rs"]
mod game_format;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use bevy::{
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use bevy_egui::{egui, EguiContexts, EguiPlugin};
use game_format::{GamePackage, GeometryKind};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
};

const GAME_FOOTER: &[u8; 8] = b"REXGAME1";

#[derive(Component)]
struct RuntimePlayer;

#[derive(Resource, Default)]
struct RuntimePlayerState {
    velocity: Vec3,
}

#[derive(Resource, Default)]
struct RuntimeUiState {
    text_inputs: HashMap<usize, String>,
    last_action: String,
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
    if package.format_version != 1 {
        return Err(format!("Unsupported game package version: {}", package.format_version));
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

fn setup_game(
    mut commands: Commands,
    package: Res<GamePackage>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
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

    let mut texture_handles = HashMap::<String, Handle<Image>>::new();
    for (asset_id, encoded) in &package.embedded_textures {
        let Ok(bytes) = BASE64.decode(encoded) else {
            continue;
        };
        let Ok(decoded) = image::load_from_memory(&bytes) else {
            continue;
        };
        let rgba = decoded.thumbnail(2048, 2048).to_rgba8();
        let texture = images.add(Image::new(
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
        texture_handles.insert(asset_id.clone(), texture);
    }

    let mut mesh_cache = HashMap::<u8, Handle<Mesh>>::new();
    let mut material_cache = HashMap::<([u8; 4], Option<String>), Handle<StandardMaterial>>::new();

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
        let material_key = (color_key, texture_key.clone());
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
                perceptual_roughness: 0.72,
                metallic: 0.0,
                ..default()
            };
            if let Some(asset_id) = texture_key.as_ref() {
                if let Some(texture) = texture_handles.get(asset_id) {
                    material.base_color_texture = Some(texture.clone());
                }
            }
            let handle = materials.add(material);
            material_cache.insert(material_key, handle.clone());
            handle
        };

        commands.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(material),
            Transform {
                translation: Vec3::from_array(object.position),
                rotation: Quat::from_array(object.rotation),
                scale: Vec3::from_array(object.half_size),
            },
            Name::new(object.name.clone()),
        ));
    }

    let spawn = package.objects.iter()
        .find(|object| object.spawn_location)
        .map(|object| Vec3::from_array(object.position) + Vec3::Y * 0.2)
        .unwrap_or(Vec3::new(0.0, 0.2, 0.0));

    let player = commands.spawn((
        RuntimePlayer,
        Transform::from_translation(spawn),
        Name::new("Player"),
    )).id();

    let body_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.16, 0.42, 0.82),
        ..default()
    });
    let skin_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.88, 0.68, 0.52),
        ..default()
    });

    let body = commands.spawn((
        Mesh3d(meshes.add(Cylinder::new(0.42, 1.15))),
        MeshMaterial3d(body_material),
        Transform::from_xyz(0.0, 0.88, 0.0),
        Name::new("Player Body"),
    )).id();
    commands.entity(player).add_child(body);

    let head = commands.spawn((
        Mesh3d(meshes.add(Sphere::new(0.34).mesh().uv(24, 16))),
        MeshMaterial3d(skin_material),
        Transform::from_xyz(0.0, 1.68, 0.0),
        Name::new("Player Head"),
    )).id();
    commands.entity(player).add_child(head);

    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(spawn.x + 12.0, spawn.y + 9.0, spawn.z + 15.0)
            .looking_at(spawn + Vec3::Y, Vec3::Y),
    ));
}

fn player_input(
    time: Res<Time>,
    keyboard: Res<ButtonInput<KeyCode>>,
    mut player_state: ResMut<RuntimePlayerState>,
    mut players: Query<&mut Transform, With<RuntimePlayer>>,
    mut cameras: Query<&mut Transform, (With<Camera3d>, Without<RuntimePlayer>)>,
) {
    let Some(mut player) = players.iter_mut().next() else {
        return;
    };
    let dt = time.delta_secs().min(0.05);
    let mut direction = Vec3::ZERO;
    if keyboard.pressed(KeyCode::KeyW) { direction.z -= 1.0; }
    if keyboard.pressed(KeyCode::KeyS) { direction.z += 1.0; }
    if keyboard.pressed(KeyCode::KeyA) { direction.x -= 1.0; }
    if keyboard.pressed(KeyCode::KeyD) { direction.x += 1.0; }
    if direction.length_squared() > 0.001 {
        direction = direction.normalize();
        let speed = if keyboard.pressed(KeyCode::ShiftLeft) || keyboard.pressed(KeyCode::ShiftRight) {
            10.5
        } else {
            6.5
        };
        player.translation += direction * speed * dt;
        player.rotation = Quat::from_rotation_y(direction.x.atan2(direction.z));
    }

    if player.translation.y <= 0.2 && player_state.velocity.y < 0.0 {
        player.translation.y = 0.2;
        player_state.velocity.y = 0.0;
    }
    if keyboard.just_pressed(KeyCode::Space) && player.translation.y <= 0.21 {
        player_state.velocity.y = 8.0;
    }
    player_state.velocity.y -= 24.0 * dt;
    player.translation.y += player_state.velocity.y * dt;

    let target = player.translation + Vec3::Y * 1.1;
    let desired_camera = target + Vec3::new(0.0, 7.0, 12.0);
    for mut camera in &mut cameras {
        camera.translation = camera.translation.lerp(desired_camera, (dt * 4.0).clamp(0.0, 1.0));
        camera.look_at(target, Vec3::Y);
    }
}

fn egui_color(color: [f32; 4]) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(
        (color[0].clamp(0.0, 1.0) * 255.0) as u8,
        (color[1].clamp(0.0, 1.0) * 255.0) as u8,
        (color[2].clamp(0.0, 1.0) * 255.0) as u8,
        (color[3].clamp(0.0, 1.0) * 255.0) as u8,
    )
}

fn game_gui(
    mut contexts: EguiContexts,
    package: Res<GamePackage>,
    mut ui_state: ResMut<RuntimeUiState>,
) {
    if package.gui.is_empty() {
        return;
    }
    let ctx = contexts.ctx_mut();
    egui::Area::new(egui::Id::new("compiled_roblox_gui"))
        .fixed_pos(egui::pos2(16.0, 16.0))
        .show(ctx, |ui| {
            egui::Frame::window(ui.style()).show(ui, |ui| {
                ui.set_min_width(220.0);
                ui.label(egui::RichText::new(&package.title).strong());
                ui.separator();
                for (index, element) in package.gui.iter().enumerate() {
                    if !element.visible {
                        continue;
                    }
                    egui::Frame::group(ui.style())
                        .fill(egui_color(element.background_color))
                        .show(ui, |ui| {
                            match element.class_name.as_str() {
                                "TextButton" | "ImageButton" => {
                                    let text = if element.text.is_empty() {
                                        element.name.as_str()
                                    } else {
                                        element.text.as_str()
                                    };
                                    if ui.add(egui::Button::new(
                                        egui::RichText::new(text).color(egui_color(element.text_color))
                                    )).clicked() {
                                        ui_state.last_action = format!("Button clicked: {}", element.name);
                                    }
                                }
                                "TextBox" => {
                                    let value = ui_state.text_inputs
                                        .entry(index)
                                        .or_insert_with(|| element.text.clone());
                                    ui.text_edit_singleline(value);
                                }
                                "Frame" => {
                                    if !element.name.is_empty() {
                                        ui.label(egui::RichText::new(&element.name).strong());
                                    }
                                }
                                "ImageLabel" => {
                                    ui.label(format!("[Image] {}", element.name));
                                }
                                _ => {
                                    ui.label(egui::RichText::new(&element.text).color(egui_color(element.text_color)));
                                }
                            }
                        });
                }
                if !ui_state.last_action.is_empty() {
                    ui.separator();
                    ui.small(&ui_state.last_action);
                }
            });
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
        "Starting '{}': {} objects, {} GUI elements, {} embedded textures.",
        title,
        package.objects.len(),
        package.gui.len(),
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
        .init_resource::<RuntimeUiState>()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title,
                resolution: (1280.0_f32, 720.0_f32).into(),
                resizable: true,
                ..default()
            }),
            ..default()
        }))
        .add_plugins(EguiPlugin)
        .add_systems(Startup, setup_game)
        .add_systems(Update, (player_input, game_gui).chain())
        .run();
}
