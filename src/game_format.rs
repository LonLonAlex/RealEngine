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
pub struct GameObject {
    pub name: String,
    pub class_name: String,
    pub geometry: GeometryKind,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub half_size: [f32; 3],
    pub color: [f32; 4],
    pub anchored: bool,
    pub texture_asset_id: Option<String>,
    pub spawn_location: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameGuiElement {
    pub class_name: String,
    pub name: String,
    pub text: String,
    pub text_color: [f32; 4],
    pub background_color: [f32; 4],
    pub visible: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Resource)]
pub struct GamePackage {
    pub format_version: u32,
    pub title: String,
    pub objects: Vec<GameObject>,
    pub gui: Vec<GameGuiElement>,
    pub script_names: Vec<String>,
    pub embedded_textures: HashMap<String, String>,
    pub warnings: Vec<String>,
}
