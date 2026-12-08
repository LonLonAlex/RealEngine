mod importer;
mod package;

use importer::{import_place, SceneDocument};
use macroquad::prelude::*;
use rfd::FileDialog;
use std::path::{Path, PathBuf};

const STUD_SCALE: f32 = 0.28;
const MAX_VISIBLE_PARTS: usize = 60_000;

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

        let open_clicked = draw_button(
            Rect::new(34.0, 205.0, 260.0, 54.0),
            "SELECT PLACE FILE",
            true,
        );

        if open_clicked {
            if let Some(path) = FileDialog::new()
                .add_filter("Roblox place", &["rbxl", "rbxlx"])
                .pick_file()
            {
                match import_place(&path) {
                    Ok(loaded) => {
                        status = format!(
                            "Loaded {}: {} instances, {} parts.",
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
        } else {
            draw_text(
                "Choose a place file to inspect its scene.",
                56.0,
                407.0,
                17.0,
                GRAY,
            );
        }

        let button_y = 488.0;
        let has_scene = scene.is_some();

        if draw_button(
            Rect::new(34.0, button_y, 220.0, 54.0),
            "PREVIEW SCENE",
            has_scene,
        ) {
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

        draw_text("CURRENT MVP SUPPORT", 34.0, 590.0, 17.0, Color::from_rgba(105, 179, 255, 255));
        draw_text(
            "3D Part boxes, position, size, color, transparency and basic free-fly camera.",
            34.0,
            620.0,
            17.0,
            Color::from_rgba(209, 213, 219, 255),
        );
        draw_text(
            "Scripts, meshes, terrain voxels, textures and full Roblox physics/API are not implemented yet.",
            34.0,
            649.0,
            16.0,
            Color::from_rgba(245, 180, 95, 255),
        );

        let status_color = if status_is_error {
            Color::from_rgba(255, 115, 115, 255)
        } else {
            Color::from_rgba(134, 220, 166, 255)
        };
        draw_rectangle(0.0, screen_height() - 46.0, screen_width(), 46.0, Color::from_rgba(20, 25, 35, 255));
        draw_text(&truncate_text(&status, 130), 34.0, screen_height() - 17.0, 16.0, status_color);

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
    let center = scene_center(&scene);
    let radius = scene_radius(&scene).max(18.0);
    let mut camera_position = center + vec3(radius, radius * 0.72, radius);
    let mut yaw = -std::f32::consts::FRAC_PI_4;
    let mut pitch = -0.32f32;
    let mut previous_mouse = {
        let (x, y) = mouse_position();
        vec2(x, y)
    };

    loop {
        let delta_time = get_frame_time().min(0.05);
        let speed = if is_key_down(KeyCode::LeftShift) { 90.0 } else { 35.0 };
        let forward = vec3(yaw.sin(), 0.0, -yaw.cos()).normalize();
        let right = vec3(-forward.z, 0.0, forward.x).normalize();

        if is_mouse_button_down(MouseButton::Right) {
            let (mouse_x, mouse_y) = mouse_position();
            let current_mouse = vec2(mouse_x, mouse_y);
            let delta = current_mouse - previous_mouse;
            yaw -= delta.x * 0.004;
            pitch = (pitch - delta.y * 0.004).clamp(-1.45, 1.45);
            previous_mouse = current_mouse;
        } else {
            let (mouse_x, mouse_y) = mouse_position();
            previous_mouse = vec2(mouse_x, mouse_y);
        }

        if is_key_down(KeyCode::W) {
            camera_position += forward * speed * delta_time;
        }
        if is_key_down(KeyCode::S) {
            camera_position -= forward * speed * delta_time;
        }
        if is_key_down(KeyCode::D) {
            camera_position += right * speed * delta_time;
        }
        if is_key_down(KeyCode::A) {
            camera_position -= right * speed * delta_time;
        }
        if is_key_down(KeyCode::Space) {
            camera_position.y += speed * delta_time;
        }
        if is_key_down(KeyCode::LeftControl) {
            camera_position.y -= speed * delta_time;
        }

        let view_direction = vec3(
            yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        )
        .normalize();

        clear_background(Color::from_rgba(120, 157, 190, 255));
        set_camera(&Camera3D {
            position: camera_position,
            target: camera_position + view_direction,
            up: vec3(0.0, 1.0, 0.0),
            fovy: 60.0f32.to_radians(),
            z_near: 0.05,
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

        set_default_camera();
        draw_rectangle(0.0, 0.0, screen_width(), 76.0, Color::from_rgba(12, 17, 25, 225));
        draw_text("RBX2EXE OFFLINE RUNTIME", 24.0, 33.0, 22.0, WHITE);
        draw_text(
            &format!("{} parts | {}", scene.parts.len(), scene.source_file),
            24.0,
            58.0,
            15.0,
            Color::from_rgba(180, 194, 210, 255),
        );
        draw_text(
            "WASD move  |  SPACE / CTRL up-down  |  SHIFT faster  |  HOLD RIGHT MOUSE to look  |  ESC exit",
            24.0,
            screen_height() - 20.0,
            16.0,
            WHITE,
        );

        if is_key_pressed(KeyCode::Escape) {
            break;
        }

        next_frame().await;
    }

    if !return_to_editor {
        // The packaged EXE exits when its game window is closed.
    }
}

fn scene_center(scene: &SceneDocument) -> Vec3 {
    if scene.parts.is_empty() {
        return vec3(0.0, 0.0, 0.0);
    }

    let mut min = vec3(f32::MAX, f32::MAX, f32::MAX);
    let mut max = vec3(f32::MIN, f32::MIN, f32::MIN);

    for part in &scene.parts {
        let position = vec3(part.position[0], part.position[1], part.position[2]);
        let half = vec3(part.size[0], part.size[1], part.size[2]) * 0.5;
        min = min.min(position - half);
        max = max.max(position + half);
    }

    (min + max) * (0.5 * STUD_SCALE)
}

fn scene_radius(scene: &SceneDocument) -> f32 {
    let mut max_distance = 0.0f32;
    for part in &scene.parts {
        let distance = vec3(part.position[0], part.position[1], part.position[2]).length()
            + vec3(part.size[0], part.size[1], part.size[2]).length() * 0.5;
        max_distance = max_distance.max(distance);
    }
    max_distance * STUD_SCALE * 0.7
}

#[allow(dead_code)]
fn _is_supported_source(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "rbxl" | "rbxlx"
    )
}
