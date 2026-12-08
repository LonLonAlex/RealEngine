mod importer;
mod package;

use importer::{import_place, AvatarColors, SceneDocument};
use macroquad::prelude::*;
use rfd::FileDialog;
use std::path::PathBuf;

const STUD_SCALE: f32 = 0.28;
const MAX_VISIBLE_PARTS: usize = 60_000;
const PLAYER_RADIUS: f32 = 0.34;
const PLAYER_HEIGHT: f32 = 5.05 * STUD_SCALE;
const WALK_SPEED: f32 = 16.0 * STUD_SCALE;
const RUN_SPEED: f32 = 24.0 * STUD_SCALE;
const JUMP_SPEED: f32 = 50.0 * STUD_SCALE;
const GRAVITY: f32 = 196.2 * STUD_SCALE;

fn window_conf() -> Conf {
    Conf {
        window_title: "RBX2EXE".to_owned(),
        window_width: 1120,
        window_height: 760,
        window_resizable: true,
        high_dpi: true,
        sample_count: 4,
        ..Default::default()
    }
}

#[derive(Clone, Copy)]
struct PlayerState {
    feet: Vec3,
    vertical_velocity: f32,
    yaw: f32,
    walk_phase: f32,
    grounded: bool,
}

impl PlayerState {
    fn spawn(scene: &SceneDocument) -> Self {
        Self {
            feet: vec3(
                scene.spawn_position[0] * STUD_SCALE,
                scene.spawn_position[1] * STUD_SCALE,
                scene.spawn_position[2] * STUD_SCALE,
            ),
            vertical_velocity: 0.0,
            yaw: 0.0,
            walk_phase: 0.0,
            grounded: true,
        }
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    match package::read_embedded_scene() {
        Ok(Some(scene)) => {
            run_game(scene, false).await;
            return;
        }
        Ok(None) => {}
        Err(error) => {
            eprintln!("Embedded scene error: {error:#}");
        }
    }

    run_editor().await;
}

async fn run_editor() {
    let mut scene: Option<SceneDocument> = None;
    let mut source_path: Option<PathBuf> = None;
    let mut status = "Select a Roblox place to begin.".to_owned();
    let mut status_is_error = false;

    loop {
        clear_background(Color::from_rgba(14, 17, 24, 255));
        draw_rectangle(0.0, 0.0, screen_width(), 88.0, Color::from_rgba(20, 25, 35, 255));
        draw_text("RBX2EXE", 32.0, 48.0, 34.0, WHITE);
        draw_text(
            "OFFLINE ROBLOX PLACE COMPILER",
            190.0,
            45.0,
            17.0,
            Color::from_rgba(148, 163, 184, 255),
        );

        draw_text("PROJECT", 34.0, 132.0, 17.0, Color::from_rgba(105, 179, 255, 255));
        draw_text(
            "Convert a local .rbxl or .rbxlx file into a portable EXE",
            34.0,
            163.0,
            21.0,
            WHITE,
        );

        if draw_button(Rect::new(34.0, 205.0, 260.0, 54.0), "SELECT PLACE FILE", true) {
            if let Some(path) = FileDialog::new()
                .add_filter("Roblox place", &["rbxl", "rbxlx"])
                .pick_file()
            {
                match import_place(&path) {
                    Ok(loaded) => {
                        status = format!(
                            "Loaded {}: {} instances, {} parts. Player spawn ready.",
                            path.file_name().and_then(|v| v.to_str()).unwrap_or("place"),
                            loaded.instance_count,
                            loaded.parts.len()
                        );
                        status_is_error = false;
                        source_path = Some(path);
                        scene = Some(loaded);
                    }
                    Err(error) => {
                        status = format!("Import failed: {error:#}");
                        status_is_error = true;
                        scene = None;
                        source_path = None;
                    }
                }
            }
        }

        draw_panel(Rect::new(34.0, 286.0, screen_width() - 68.0, 174.0));
        draw_text("SOURCE FILE", 56.0, 319.0, 16.0, Color::from_rgba(148, 163, 184, 255));

        let source_label = source_path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "No file selected".to_owned());
        draw_text(
            &truncate_text(&source_label, 96),
            56.0,
            352.0,
            18.0,
            if source_path.is_some() { WHITE } else { GRAY },
        );

        if let Some(current) = &scene {
            draw_stat("INSTANCES", &current.instance_count.to_string(), 56.0, 401.0);
            draw_stat("PARTS", &current.parts.len().to_string(), 270.0, 401.0);
            draw_stat("SCRIPTS", &current.script_count.to_string(), 470.0, 401.0);
            draw_stat("PLAYER", "R15 BLOCKY", 650.0, 401.0);
        } else {
            draw_text(
                "Choose a place file to inspect its scene and player spawn.",
                56.0,
                407.0,
                17.0,
                GRAY,
            );
        }

        let button_y = 488.0;
        let has_scene = scene.is_some();

        if draw_button(Rect::new(34.0, button_y, 220.0, 54.0), "PREVIEW GAME", has_scene) {
            if let Some(current) = scene.clone() {
                run_game(current, true).await;
            }
        }

        if draw_button(
            Rect::new(270.0, button_y, 280.0, 54.0),
            "BUILD STANDALONE EXE",
            has_scene,
        ) {
            if let Some(current) = scene.as_ref() {
                let suggested_name = source_path
                    .as_ref()
                    .and_then(|path| path.file_stem())
                    .and_then(|name| name.to_str())
                    .map(|name| format!("{name}-standalone.exe"))
                    .unwrap_or_else(|| "RobloxGame.exe".to_owned());

                if let Some(mut output_path) = FileDialog::new()
                    .add_filter("Windows executable", &["exe"])
                    .set_file_name(&suggested_name)
                    .save_file()
                {
                    if output_path.extension().is_none() {
                        output_path.set_extension("exe");
                    }
                    match package::build_standalone_exe(&output_path, current) {
                        Ok(()) => {
                            status = format!("Built standalone EXE: {}", output_path.display());
                            status_is_error = false;
                        }
                        Err(error) => {
                            status = format!("Build failed: {error:#}");
                            status_is_error = true;
                        }
                    }
                }
            }
        }

        draw_text("PLAYER RUNTIME", 34.0, 590.0, 17.0, Color::from_rgba(105, 179, 255, 255));
        draw_text(
            "Roblox-style blocky avatar, third-person camera, WASD movement and jump.",
            34.0,
            620.0,
            17.0,
            Color::from_rgba(209, 213, 219, 255),
        );
        draw_text(
            "Custom avatar meshes, face textures, hair, layered clothing and Luau are not implemented yet.",
            34.0,
            649.0,
            15.0,
            Color::from_rgba(245, 180, 95, 255),
        );

        let status_color = if status_is_error {
            Color::from_rgba(255, 115, 115, 255)
        } else {
            Color::from_rgba(134, 220, 166, 255)
        };
        draw_rectangle(
            0.0,
            screen_height() - 46.0,
            screen_width(),
            46.0,
            Color::from_rgba(20, 25, 35, 255),
        );
        draw_text(
            &truncate_text(&status, 130),
            34.0,
            screen_height() - 17.0,
            16.0,
            status_color,
        );

        next_frame().await;
    }
}

fn draw_panel(rect: Rect) {
    draw_rectangle(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        Color::from_rgba(24, 30, 42, 255),
    );
    draw_rectangle_lines(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        1.0,
        Color::from_rgba(49, 61, 80, 255),
    );
}

fn draw_button(rect: Rect, label: &str, enabled: bool) -> bool {
    let mouse = mouse_position();
    let hovered = rect.contains(vec2(mouse.0, mouse.1));
    let color = if !enabled {
        Color::from_rgba(47, 53, 65, 255)
    } else if hovered {
        Color::from_rgba(48, 117, 190, 255)
    } else {
        Color::from_rgba(34, 91, 151, 255)
    };

    draw_rectangle(rect.x, rect.y, rect.w, rect.h, color);
    draw_rectangle_lines(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        1.0,
        Color::from_rgba(80, 145, 205, 255),
    );

    let text_size = measure_text(label, None, 18, 1.0);
    draw_text(
        label,
        rect.x + (rect.w - text_size.width) * 0.5,
        rect.y + rect.h * 0.5 + 6.0,
        18.0,
        if enabled { WHITE } else { GRAY },
    );

    enabled && hovered && is_mouse_button_pressed(MouseButton::Left)
}

fn draw_stat(label: &str, value: &str, x: f32, y: f32) {
    draw_text(label, x, y, 13.0, Color::from_rgba(148, 163, 184, 255));
    draw_text(value, x, y + 28.0, 24.0, WHITE);
}

fn truncate_text(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_owned();
    }
    let clipped: String = value.chars().take(max_chars.saturating_sub(3)).collect();
    format!("{clipped}...")
}

async fn run_game(scene: SceneDocument, return_to_editor: bool) {
    let spawn = PlayerState::spawn(&scene);
    let mut player = spawn;
    let mut camera_yaw = 0.0f32;
    let mut camera_pitch = -0.12f32;
    let mut previous_mouse = {
        let (x, y) = mouse_position();
        vec2(x, y)
    };
    let mut respawn_message = 0.0f32;

    loop {
        let dt = get_frame_time().clamp(0.001, 0.05);

        // Third-person camera orbit. Hold the right mouse button to look around.
        if is_mouse_button_down(MouseButton::Right) {
            let (mouse_x, mouse_y) = mouse_position();
            let current_mouse = vec2(mouse_x, mouse_y);
            let delta = current_mouse - previous_mouse;
            camera_yaw -= delta.x * 0.0045;
            camera_pitch = (camera_pitch + delta.y * 0.0035).clamp(-0.85, 0.35);
            previous_mouse = current_mouse;
        } else {
            let (mouse_x, mouse_y) = mouse_position();
            previous_mouse = vec2(mouse_x, mouse_y);
        }

        let camera_forward = vec3(camera_yaw.sin(), 0.0, -camera_yaw.cos()).normalize();
        let camera_right = vec3(camera_yaw.cos(), 0.0, camera_yaw.sin()).normalize();
        let forward_input =
            (is_key_down(KeyCode::W) as i32 - is_key_down(KeyCode::S) as i32) as f32;
        let side_input =
            (is_key_down(KeyCode::D) as i32 - is_key_down(KeyCode::A) as i32) as f32;
        let mut move_direction = camera_forward * forward_input + camera_right * side_input;

        if move_direction.length_squared() > 0.001 {
            move_direction = move_direction.normalize();
            player.yaw = move_direction.x.atan2(-move_direction.z);
            let speed = if is_key_down(KeyCode::LeftShift) {
                RUN_SPEED
            } else {
                WALK_SPEED
            };
            let horizontal_step = move_direction * speed * dt;
            move_player_horizontal(&scene, &mut player, horizontal_step);
            player.walk_phase += dt * if speed == RUN_SPEED { 13.0 } else { 9.0 };
        }

        if is_key_pressed(KeyCode::Space) && player.grounded {
            player.vertical_velocity = JUMP_SPEED;
            player.grounded = false;
        }

        player.vertical_velocity -= GRAVITY * dt;
        let next_y = player.feet.y + player.vertical_velocity * dt;

        if player.vertical_velocity <= 0.0 {
            if let Some(ground_y) = ground_height_at(
                &scene,
                player.feet.x,
                player.feet.z,
                player.feet.y + 0.18,
            ) {
                if player.feet.y >= ground_y - 0.08 && next_y <= ground_y + 0.025 {
                    player.feet.y = ground_y;
                    player.vertical_velocity = 0.0;
                    player.grounded = true;
                } else {
                    player.feet.y = next_y;
                    player.grounded = false;
                }
            } else {
                player.feet.y = next_y;
                player.grounded = false;
            }
        } else {
            player.feet.y = next_y;
            player.grounded = false;
        }

        // If a player falls out of the map, return to the original spawn point.
        if player.feet.y < spawn.feet.y - 30.0 * STUD_SCALE {
            player = spawn;
            respawn_message = 2.0;
        }
        respawn_message = (respawn_message - dt).max(0.0);

        clear_background(Color::from_rgba(120, 157, 190, 255));

        let look_target = player.feet + vec3(0.0, 3.05 * STUD_SCALE, 0.0);
        let camera_direction = vec3(
            camera_yaw.sin() * camera_pitch.cos(),
            camera_pitch.sin(),
            -camera_yaw.cos() * camera_pitch.cos(),
        )
        .normalize();
        let camera_position = look_target - camera_direction * (7.5 * STUD_SCALE);

        set_camera(&Camera3D {
            position: camera_position,
            target: look_target,
            up: vec3(0.0, 1.0, 0.0),
            fovy: 70.0f32.to_radians(),
            z_near: 0.03,
            z_far: 100_000.0,
            ..Default::default()
        });

        draw_grid(100, 1.0, Color::from_rgba(95, 105, 115, 255), Color::from_rgba(45, 55, 65, 255));

        for part in scene.parts.iter().take(MAX_VISIBLE_PARTS) {
            if part.transparency >= 0.98 {
                continue;
            }

            let position = vec3(
                part.position[0] * STUD_SCALE,
                part.position[1] * STUD_SCALE,
                part.position[2] * STUD_SCALE,
            );
            let size = vec3(
                part.size[0] * STUD_SCALE,
                part.size[1] * STUD_SCALE,
                part.size[2] * STUD_SCALE,
            );
            let color = Color::new(
                part.color[0].clamp(0.0, 1.0),
                part.color[1].clamp(0.0, 1.0),
                part.color[2].clamp(0.0, 1.0),
                1.0 - part.transparency,
            );
            draw_cube(position, size, None, color);
        }

        draw_player_avatar(player, &scene.avatar_colors);

        set_default_camera();
        draw_rectangle(0.0, 0.0, screen_width(), 82.0, Color::from_rgba(12, 17, 25, 225));
        draw_text("RBX2EXE OFFLINE RUNTIME", 24.0, 31.0, 21.0, WHITE);
        draw_text(
            &format!("{} | {} parts", scene.source_file, scene.parts.len()),
            24.0,
            56.0,
            15.0,
            Color::from_rgba(180, 194, 210, 255),
        );

        draw_text(
            "WASD move  |  SPACE jump  |  SHIFT run  |  HOLD RIGHT MOUSE to look  |  ESC exit",
            24.0,
            screen_height() - 20.0,
            16.0,
            WHITE,
        );

        if respawn_message > 0.0 {
            draw_rectangle(
                screen_width() * 0.5 - 105.0,
                100.0,
                210.0,
                36.0,
                Color::from_rgba(10, 15, 20, 210),
            );
            draw_text(
                "RESPAWNING...",
                screen_width() * 0.5 - 76.0,
                124.0,
                18.0,
                WHITE,
            );
        }

        if is_key_pressed(KeyCode::Escape) {
            break;
        }
        next_frame().await;
    }

    if !return_to_editor {
        // A packaged game exits when its window is closed.
    }
}

fn move_player_horizontal(scene: &SceneDocument, player: &mut PlayerState, step: Vec3) {
    let next_x = player.feet.x + step.x;
    if !collides_at(scene, next_x, player.feet.z, player.feet.y) {
        player.feet.x = next_x;
    }

    let next_z = player.feet.z + step.z;
    if !collides_at(scene, player.feet.x, next_z, player.feet.y) {
        player.feet.z = next_z;
    }
}

fn collides_at(scene: &SceneDocument, x: f32, z: f32, feet_y: f32) -> bool {
    for part in &scene.parts {
        if !part.can_collide || part.transparency >= 0.98 {
            continue;
        }

        let center_x = part.position[0] * STUD_SCALE;
        let center_y = part.position[1] * STUD_SCALE;
        let center_z = part.position[2] * STUD_SCALE;
        let half_x = part.size[0] * STUD_SCALE * 0.5;
        let half_y = part.size[1] * STUD_SCALE * 0.5;
        let half_z = part.size[2] * STUD_SCALE * 0.5;

        let min_y = center_y - half_y;
        let max_y = center_y + half_y;

        let overlaps_x = x + PLAYER_RADIUS > center_x - half_x
            && x - PLAYER_RADIUS < center_x + half_x;
        let overlaps_z = z + PLAYER_RADIUS > center_z - half_z
            && z - PLAYER_RADIUS < center_z + half_z;
        let overlaps_y = feet_y < max_y - 0.025 && feet_y + PLAYER_HEIGHT > min_y + 0.025;

        if overlaps_x && overlaps_z && overlaps_y {
            return true;
        }
    }
    false
}

fn ground_height_at(scene: &SceneDocument, x: f32, z: f32, max_height: f32) -> Option<f32> {
    let mut best: Option<f32> = None;

    for part in &scene.parts {
        if !part.can_collide || part.transparency >= 0.98 {
            continue;
        }

        let center_x = part.position[0] * STUD_SCALE;
        let center_y = part.position[1] * STUD_SCALE;
        let center_z = part.position[2] * STUD_SCALE;
        let half_x = part.size[0] * STUD_SCALE * 0.5;
        let half_y = part.size[1] * STUD_SCALE * 0.5;
        let half_z = part.size[2] * STUD_SCALE * 0.5;
        let top = center_y + half_y;

        let covers_player = x + PLAYER_RADIUS * 0.65 >= center_x - half_x
            && x - PLAYER_RADIUS * 0.65 <= center_x + half_x
            && z + PLAYER_RADIUS * 0.65 >= center_z - half_z
            && z - PLAYER_RADIUS * 0.65 <= center_z + half_z;

        if covers_player && top <= max_height {
            best = Some(best.map_or(top, |current| current.max(top)));
        }
    }

    best
}

fn draw_player_avatar(player: PlayerState, colors: &AvatarColors) {
    let root = player.feet;
    let yaw = player.yaw;
    let moving = player.walk_phase.sin();
    let leg_swing = if player.grounded { moving * 0.28 } else { 0.0 };
    let arm_swing = -leg_swing * 0.85;

    let head = to_color(colors.head);
    let torso = to_color(colors.torso);
    let left_arm = to_color(colors.left_arm);
    let right_arm = to_color(colors.right_arm);
    let left_leg = to_color(colors.left_leg);
    let right_leg = to_color(colors.right_leg);
    let dark_face = Color::from_rgba(25, 25, 25, 255);

    // Blocky R15-style body: feet, lower/upper legs, two torso segments,
    // two-section arms, hands and a separate head.
    draw_avatar_box(root, yaw, [-0.46, 0.18, leg_swing * 0.55], [0.82, 0.36, 1.04], left_leg);
    draw_avatar_box(root, yaw, [0.46, 0.18, -leg_swing * 0.55], [0.82, 0.36, 1.04], right_leg);

    draw_avatar_box(root, yaw, [-0.46, 0.72, leg_swing * 0.95], [0.74, 0.92, 0.76], left_leg);
    draw_avatar_box(root, yaw, [0.46, 0.72, -leg_swing * 0.95], [0.74, 0.92, 0.76], right_leg);

    draw_avatar_box(root, yaw, [-0.46, 1.57, leg_swing * 0.45], [0.82, 0.92, 0.82], left_leg);
    draw_avatar_box(root, yaw, [0.46, 1.57, -leg_swing * 0.45], [0.82, 0.92, 0.82], right_leg);

    draw_avatar_box(root, yaw, [0.0, 2.47, 0.0], [1.56, 0.82, 0.86], torso);
    draw_avatar_box(root, yaw, [0.0, 3.30, 0.0], [1.72, 0.96, 0.94], torso);

    draw_avatar_box(root, yaw, [-1.03, 2.94, arm_swing * 0.55], [0.70, 0.92, 0.72], left_arm);
    draw_avatar_box(root, yaw, [1.03, 2.94, -arm_swing * 0.55], [0.70, 0.92, 0.72], right_arm);
    draw_avatar_box(root, yaw, [-1.03, 2.10, arm_swing], [0.64, 0.88, 0.66], left_arm);
    draw_avatar_box(root, yaw, [1.03, 2.10, -arm_swing], [0.64, 0.88, 0.66], right_arm);
    draw_avatar_box(root, yaw, [-1.03, 1.63, arm_swing * 1.12], [0.66, 0.40, 0.68], left_arm);
    draw_avatar_box(root, yaw, [1.03, 1.63, -arm_swing * 1.12], [0.66, 0.40, 0.68], right_arm);

    draw_avatar_box(root, yaw, [0.0, 4.47, 0.0], [1.12, 1.12, 1.12], head);

    // Minimal Roblox-like face on the front (-Z) side of the head.
    let eye_left = local_to_world(root, [-0.23, 4.57, -0.57], yaw);
    let eye_right = local_to_world(root, [0.23, 4.57, -0.57], yaw);
    draw_sphere(eye_left, 0.022, None, dark_face);
    draw_sphere(eye_right, 0.022, None, dark_face);

    let mouth_left = local_to_world(root, [-0.15, 4.31, -0.575], yaw);
    let mouth_middle = local_to_world(root, [0.0, 4.28, -0.585], yaw);
    let mouth_right = local_to_world(root, [0.15, 4.31, -0.575], yaw);
    draw_line_3d(mouth_left, mouth_middle, dark_face);
    draw_line_3d(mouth_middle, mouth_right, dark_face);
}

fn draw_avatar_box(root: Vec3, yaw: f32, center_studs: [f32; 3], size_studs: [f32; 3], color: Color) {
    let half = vec3(
        size_studs[0] * STUD_SCALE * 0.5,
        size_studs[1] * STUD_SCALE * 0.5,
        size_studs[2] * STUD_SCALE * 0.5,
    );
    let local_center = vec3(
        center_studs[0] * STUD_SCALE,
        center_studs[1] * STUD_SCALE,
        center_studs[2] * STUD_SCALE,
    );

    let local_corners = [
        vec3(-half.x, -half.y, -half.z),
        vec3(half.x, -half.y, -half.z),
        vec3(half.x, half.y, -half.z),
        vec3(-half.x, half.y, -half.z),
        vec3(-half.x, -half.y, half.z),
        vec3(half.x, -half.y, half.z),
        vec3(half.x, half.y, half.z),
        vec3(-half.x, half.y, half.z),
    ];

    let vertices = local_corners
        .iter()
        .map(|corner| {
            let local = local_center + *corner;
            Vertex::new2(local_to_world(root, [local.x / STUD_SCALE, local.y / STUD_SCALE, local.z / STUD_SCALE], yaw), vec2(0.0, 0.0), color)
        })
        .collect();

    let mesh = Mesh {
        vertices,
        indices: vec![
            0, 1, 2, 0, 2, 3,
            4, 6, 5, 4, 7, 6,
            0, 3, 7, 0, 7, 4,
            1, 5, 6, 1, 6, 2,
            0, 4, 5, 0, 5, 1,
            3, 2, 6, 3, 6, 7,
        ],
        texture: None,
    };
    draw_mesh(&mesh);
}

fn local_to_world(root: Vec3, local_studs: [f32; 3], yaw: f32) -> Vec3 {
    let x = local_studs[0] * STUD_SCALE;
    let y = local_studs[1] * STUD_SCALE;
    let z = local_studs[2] * STUD_SCALE;
    let cosine = yaw.cos();
    let sine = yaw.sin();
    root + vec3(x * cosine + z * sine, y, -x * sine + z * cosine)
}

fn to_color(value: [f32; 3]) -> Color {
    Color::new(
        value[0].clamp(0.0, 1.0),
        value[1].clamp(0.0, 1.0),
        value[2].clamp(0.0, 1.0),
        1.0,
    )
}
