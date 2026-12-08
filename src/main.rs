use bevy::{
    math::EulerRot,
    input::mouse::{MouseMotion, MouseWheel},
    prelude::*,
};
use bevy_egui::{egui, EguiContexts, EguiPlugin};
use serde::{Deserialize, Serialize};

fn main() {
    App::new()
        .insert_resource(ClearColor(Color::srgb(0.075, 0.09, 0.12)))
        .insert_resource(AmbientLight {
            color: Color::WHITE,
            brightness: 180.0,
        })
        .init_resource::<EditorState>()
        .init_resource::<OrbitCamera>()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "RealEngine".to_string(),
                resolution: (1440.0, 900.0).into(),
                resizable: true,
                ..default()
            }),
            ..default()
        }))
        .add_plugins(EguiPlugin)
        .add_systems(Startup, setup_scene)
        .add_systems(Update, (camera_controls, editor_ui, simulate_scene))
        .run();
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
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
}

#[derive(Component, Clone)]
struct EditorObject {
    id: u32,
    kind: ObjectKind,
    color: [f32; 4],
    anchored: bool,
    velocity: Vec3,
}

#[derive(Component)]
struct EditorCamera;

#[derive(Resource)]
struct EditorState {
    selected: Option<Entity>,
    next_id: u32,
    playing: bool,
    project_name: String,
    project_path: String,
    status: String,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            selected: None,
            next_id: 1,
            playing: false,
            project_name: "Мой первый проект".to_string(),
            project_path: "MyFirstProject.realproj".to_string(),
            status: "Готово. Создай объект или выбери его в обозревателе.".to_string(),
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
            focus: Vec3::ZERO,
            yaw: 0.78,
            pitch: 0.48,
            distance: 18.0,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct ProjectFile {
    format_version: u32,
    name: String,
    objects: Vec<SavedObject>,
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
}

fn setup_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut state: ResMut<EditorState>,
) {
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(14.0, 12.0, 14.0).looking_at(Vec3::ZERO, Vec3::Y),
        EditorCamera,
    ));

    commands.spawn((
        DirectionalLight {
            illuminance: 12_000.0,
            shadows_enabled: true,
            ..default()
        },
        Transform::from_xyz(8.0, 16.0, 8.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    let floor_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.105, 0.125, 0.155),
        perceptual_roughness: 1.0,
        ..default()
    });
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(100.0, 100.0))),
        MeshMaterial3d(floor_material),
        Transform::from_xyz(0.0, -0.035, 0.0),
    ));

    let grid_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.19, 0.22, 0.27),
        unlit: true,
        ..default()
    });
    let axis_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.33, 0.42, 0.52),
        unlit: true,
        ..default()
    });

    for n in -40..=40 {
        let n = n as f32;
        let material = if n == 0 {
            axis_material.clone()
        } else {
            grid_material.clone()
        };
        commands.spawn((
            Mesh3d(meshes.add(Cuboid::new(0.018, 0.008, 80.0))),
            MeshMaterial3d(material.clone()),
            Transform::from_xyz(n, 0.008, 0.0),
        ));
        commands.spawn((
            Mesh3d(meshes.add(Cuboid::new(80.0, 0.008, 0.018))),
            MeshMaterial3d(material),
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
        metallic: 0.05,
        perceptual_roughness: 0.72,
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

fn camera_controls(
    time: Res<Time>,
    keyboard: Res<ButtonInput<KeyCode>>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    mut mouse_motion: EventReader<MouseMotion>,
    mut mouse_wheel: EventReader<MouseWheel>,
    mut orbit: ResMut<OrbitCamera>,
    mut cameras: Query<&mut Transform, With<EditorCamera>>,
) {
    let dt = time.delta_seconds();

    if mouse_buttons.pressed(MouseButton::Right) {
        for event in mouse_motion.read() {
            orbit.yaw -= event.delta.x * 0.006;
            orbit.pitch = (orbit.pitch + event.delta.y * 0.006).clamp(0.08, 1.48);
        }
    } else {
        for _ in mouse_motion.read() {}
    }

    for event in mouse_wheel.read() {
        orbit.distance = (orbit.distance - event.y * 1.2).clamp(3.0, 100.0);
    }

    let mut movement = Vec3::ZERO;
    let forward = Vec3::new(-orbit.yaw.cos(), 0.0, -orbit.yaw.sin());
    let right = Vec3::new(orbit.yaw.sin(), 0.0, -orbit.yaw.cos());

    if keyboard.pressed(KeyCode::KeyW) {
        movement += forward;
    }
    if keyboard.pressed(KeyCode::KeyS) {
        movement -= forward;
    }
    if keyboard.pressed(KeyCode::KeyD) {
        movement += right;
    }
    if keyboard.pressed(KeyCode::KeyA) {
        movement -= right;
    }
    if keyboard.pressed(KeyCode::KeyE) {
        movement += Vec3::Y;
    }
    if keyboard.pressed(KeyCode::KeyQ) {
        movement -= Vec3::Y;
    }

    if movement.length_squared() > 0.0 {
        let speed = (orbit.distance * 0.7).max(4.0) * dt;
        orbit.focus += movement.normalize() * speed;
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

fn editor_ui(
    mut contexts: EguiContexts,
    mut commands: Commands,
    mut state: ResMut<EditorState>,
    mut objects: Query<(
        Entity,
        &mut Transform,
        &mut Name,
        &mut EditorObject,
        &Mesh3d,
        &MeshMaterial3d<StandardMaterial>,
    )>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let ctx = contexts.ctx_mut();
    ctx.set_visuals(egui::Visuals::dark());

    let rows: Vec<(Entity, String, ObjectKind)> = objects.iter_mut()
        .map(|(entity, _, name, object, _, _)| {
            (entity, name.as_str().to_string(), object.kind)
        })
        .collect();

    let mut create_kind: Option<ObjectKind> = None;
    let mut delete_selected = false;
    let mut duplicate_selected = false;
    let mut save_project = false;
    let mut load_project = false;

    egui::TopBottomPanel::top("realengine_toolbar")
        .exact_height(44.0)
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                ui.heading(
                    egui::RichText::new("RealEngine")
                        .strong()
                        .color(egui::Color32::from_rgb(105, 180, 255)),
                );
                ui.separator();

                if ui.button("＋ Блок").clicked() {
                    create_kind = Some(ObjectKind::Block);
                }
                if ui.button("＋ Сфера").clicked() {
                    create_kind = Some(ObjectKind::Sphere);
                }
                if ui.button("＋ Цилиндр").clicked() {
                    create_kind = Some(ObjectKind::Cylinder);
                }

                ui.separator();
                if ui.button("Копировать").clicked() {
                    duplicate_selected = true;
                }
                if ui.button("Удалить").clicked() {
                    delete_selected = true;
                }

                ui.separator();
                let play_label = if state.playing { "■ Стоп" } else { "▶ Играть" };
                if ui.button(play_label).clicked() {
                    state.playing = !state.playing;
                    state.status = if state.playing {
                        "Режим игры запущен".to_string()
                    } else {
                        "Режим игры остановлен".to_string()
                    };
                }

                ui.separator();
                ui.label("Файл:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.project_path)
                        .desired_width(170.0),
                );
                if ui.button("Сохранить").clicked() {
                    save_project = true;
                }
                if ui.button("Открыть").clicked() {
                    load_project = true;
                }
            });
        });

    egui::SidePanel::left("realengine_explorer")
        .default_width(228.0)
        .resizable(true)
        .show(ctx, |ui| {
            ui.heading("Обозреватель");
            ui.label(
                egui::RichText::new("СЦЕНА")
                    .small()
                    .color(egui::Color32::from_rgb(120, 160, 205)),
            );
            ui.separator();

            for (entity, name, kind) in &rows {
                let selected = state.selected == Some(*entity);
                let label = format!("  {}   {}", kind.label(), name);
                if ui.selectable_label(selected, label).clicked() {
                    state.selected = Some(*entity);
                }
            }

            ui.add_space(12.0);
            ui.separator();
            ui.heading("Создать");
            ui.horizontal_wrapped(|ui| {
                if ui.button("Блок").clicked() {
                    create_kind = Some(ObjectKind::Block);
                }
                if ui.button("Сфера").clicked() {
                    create_kind = Some(ObjectKind::Sphere);
                }
                if ui.button("Цилиндр").clicked() {
                    create_kind = Some(ObjectKind::Cylinder);
                }
            });

            ui.add_space(12.0);
            ui.label("Подсказки");
            ui.small("ПКМ + мышь — вращение камеры");
            ui.small("Колесо — приближение");
            ui.small("WASD — перемещение камеры");
            ui.small("Q / E — вниз / вверх");
        });

    egui::SidePanel::right("realengine_inspector")
        .default_width(286.0)
        .resizable(true)
        .show(ctx, |ui| {
            ui.heading("Свойства");
            ui.separator();

            if let Some(selected) = state.selected {
                match objects.get_mut(selected) {
                    Ok((_, mut transform, mut name, mut object, _, material_handle)) => {
                        ui.label(
                            egui::RichText::new(object.kind.label())
                                .color(egui::Color32::from_rgb(105, 180, 255)),
                        );

                        let mut object_name = name.as_str().to_string();
                        ui.label("Имя");
                        if ui.text_edit_singleline(&mut object_name).changed() {
                            *name = Name::new(object_name);
                        }

                        ui.add_space(8.0);
                        ui.collapsing("Положение", |ui| {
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

                        ui.collapsing("Вращение", |ui| {
                            let (rx, ry, rz) = transform.rotation.to_euler(EulerRot::XYZ);
                            let mut degrees = [rx.to_degrees(), ry.to_degrees(), rz.to_degrees()];
                            let mut changed = false;
                            for (axis, value) in ["X", "Y", "Z"].iter().zip(degrees.iter_mut()) {
                                ui.horizontal(|ui| {
                                    ui.label(*axis);
                                    changed |= ui
                                        .add(egui::DragValue::new(value).speed(1.0).suffix("°"))
                                        .changed();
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

                        ui.collapsing("Размер", |ui| {
                            ui.horizontal(|ui| {
                                ui.label("X");
                                ui.add(egui::DragValue::new(&mut transform.scale.x).speed(0.05).clamp_range(0.05..=100.0));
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

                        ui.collapsing("Внешний вид", |ui| {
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

                        ui.add_space(6.0);
                        ui.checkbox(&mut object.anchored, "Закреплён (Anchored)");
                    }
                    Err(_) => {
                        ui.label("Объект больше не существует.");
                    }
                }
            } else {
                ui.label("Выбери объект в обозревателе.");
                ui.small("Здесь появятся его параметры: положение, вращение, размер и цвет.");
            }
        });

    egui::TopBottomPanel::bottom("realengine_status")
        .exact_height(26.0)
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let mode = if state.playing { "ИГРА" } else { "РЕДАКТОР" };
                ui.label(
                    egui::RichText::new(mode)
                        .strong()
                        .color(if state.playing {
                            egui::Color32::LIGHT_GREEN
                        } else {
                            egui::Color32::from_rgb(110, 180, 255)
                        }),
                );
                ui.separator();
                ui.label(&state.status);
                ui.separator();
                ui.label(format!("Объектов: {}", rows.len()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label("RealEngine 0.1.0");
                });
            });
        });

    if let Some(kind) = create_kind {
        spawn_new_object(
            &mut commands,
            &mut meshes,
            &mut materials,
            &mut state,
            kind,
        );
    }

    if delete_selected {
        if let Some(entity) = state.selected.take() {
            commands.entity(entity).despawn();
            state.status = "Объект удалён".to_string();
        }
    }

    if duplicate_selected {
        if let Some(entity) = state.selected {
            if let Ok((_, transform, name, object, mesh, material)) = objects.get(entity) {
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
                state.selected = Some(new_entity);
                state.status = "Объект скопирован".to_string();
            }
        }
    }

    if save_project {
        let saved_objects: Vec<SavedObject> = objects.iter_mut()
            .map(|(_, transform, name, object, _, _)| SavedObject {
                id: object.id,
                name: name.as_str().to_string(),
                kind: object.kind,
                position: transform.translation.to_array(),
                rotation: transform.rotation.to_array(),
                scale: transform.scale.to_array(),
                color: object.color,
                anchored: object.anchored,
            })
            .collect();

        let project = ProjectFile {
            format_version: 1,
            name: state.project_name.clone(),
            objects: saved_objects,
        };

        match serde_json::to_string_pretty(&project)
            .map_err(|error| error.to_string())
            .and_then(|json| {
                std::fs::write(&state.project_path, json).map_err(|error| error.to_string())
            }) {
            Ok(()) => state.status = format!("Проект сохранён: {}", state.project_path),
            Err(error) => state.status = format!("Ошибка сохранения: {error}"),
        }
    }

    if load_project {
        match std::fs::read_to_string(&state.project_path)
            .map_err(|error| error.to_string())
            .and_then(|contents| {
                serde_json::from_str::<ProjectFile>(&contents).map_err(|error| error.to_string())
            }) {
            Ok(project) => {
                let old_entities: Vec<Entity> =
                    objects.iter_mut().map(|(entity, _, _, _, _, _)| entity).collect();
                for entity in old_entities {
                    commands.entity(entity).despawn();
                }

                let mut first_entity = None;
                let mut highest_id = 0;
                for saved in project.objects {
                    highest_id = highest_id.max(saved.id);
                    let mesh = mesh_for_kind(saved.kind, &mut meshes);
                    let material = materials.add(material_for_color(saved.color));
                    let entity = commands
                        .spawn((
                            Mesh3d(mesh),
                            MeshMaterial3d(material),
                            Transform {
                                translation: Vec3::from_array(saved.position),
                                rotation: Quat::from_array(saved.rotation),
                                scale: Vec3::from_array(saved.scale),
                            },
                            Name::new(saved.name),
                            EditorObject {
                                id: saved.id,
                                kind: saved.kind,
                                color: saved.color,
                                anchored: saved.anchored,
                                velocity: Vec3::ZERO,
                            },
                        ))
                        .id();

                    if first_entity.is_none() {
                        first_entity = Some(entity);
                    }
                }

                state.selected = first_entity;
                state.next_id = highest_id + 1;
                state.project_name = project.name;
                state.status = format!("Проект загружен: {}", state.project_path);
            }
            Err(error) => state.status = format!("Ошибка открытия: {error}"),
        }
    }
}

fn simulate_scene(
    time: Res<Time>,
    state: Res<EditorState>,
    mut objects: Query<(&mut Transform, &mut EditorObject)>,
) {
    if !state.playing {
        return;
    }

    let dt = time.delta_seconds().min(0.05);
    for (mut transform, mut object) in &mut objects {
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
