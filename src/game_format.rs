use bevy::prelude::Resource;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum GeometryKind {
    Block,
    Sphere,
    Cylinder,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameTexture {
    pub asset_id: String,
    // Roblox NormalId: Right=0, Top=1, Back=2, Left=3, Front=4, Bottom=5.
    pub face: i32,
    pub tiled: bool,
    pub studs_per_tile_u: f32,
    pub studs_per_tile_v: f32,
    pub color: [f32; 4],
    pub transparency: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameObject {
    pub name: String,
    pub class_name: String,
    pub geometry: GeometryKind,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub half_size: [f32; 3],
    pub color: [f32; 4],
    pub transparency: f32,
    pub anchored: bool,
    pub texture_asset_id: Option<String>,
    pub normal_texture_id: Option<String>,
    pub roughness_texture_id: Option<String>,
    pub metalness_texture_id: Option<String>,
    pub face_textures: Vec<GameTexture>,
    pub spawn_location: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameGuiElement {
    pub class_name: String,
    pub name: String,
    pub parent_index: Option<usize>,
    pub is_screen_gui: bool,
    pub enabled: bool,
    pub position: [f32; 4], // X scale, X offset, Y scale, Y offset
    pub size: [f32; 4],     // X scale, X offset, Y scale, Y offset
    pub anchor_point: [f32; 2],
    pub padding: [f32; 8], // Left, top, right, bottom as scale/offset pairs
    pub layout_mode: i32,  // 0 none, 1 vertical list, 2 horizontal list
    pub layout_padding: [f32; 2],
    pub layout_horizontal_alignment: i32,
    pub layout_vertical_alignment: i32,
    pub layout_order: i32,
    pub corner_radius: [f32; 2],
    pub rotation: f32,
    pub z_index: i32,
    pub display_order: i32,
    pub visible: bool,
    pub background_color: [f32; 4],
    pub background_transparency: f32,
    pub border_color: [f32; 4],
    pub border_size: f32,
    pub text: String,
    pub text_color: [f32; 4],
    pub text_transparency: f32,
    pub text_size: f32,
    pub text_x_alignment: i32,
    pub text_y_alignment: i32,
    pub text_wrapped: bool,
    pub text_scaled: bool,
    pub image_asset_id: Option<String>,
    pub image_transparency: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameScript {
    pub class_name: String,
    pub name: String,
    pub source: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameAvatar {
    pub username: String,
    pub user_id: u64,
    pub obj: String,
    pub mtl: String,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize, Resource)]
pub struct GamePackage {
    pub format_version: u32,
    pub title: String,
    pub objects: Vec<GameObject>,
    pub gui: Vec<GameGuiElement>,
    pub scripts: Vec<GameScript>,
    pub avatar: Option<GameAvatar>,
    pub embedded_textures: HashMap<String, String>,
    pub warnings: Vec<String>,
}
