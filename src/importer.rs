use anyhow::{bail, Context, Result};
use rbx_dom_weak::{types::Variant, WeakDom};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

const PART_CLASSES: &[&str] = &[
    "Part",
    "MeshPart",
    "UnionOperation",
    "WedgePart",
    "CornerWedgePart",
    "TrussPart",
    "SpawnLocation",
    "Seat",
    "VehicleSeat",
    "SkateboardPlatform",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScenePart {
    pub name: String,
    pub class_name: String,
    pub position: [f32; 3],
    pub size: [f32; 3],
    pub color: [f32; 3],
    pub transparency: f32,
    pub anchored: bool,
    pub can_collide: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneDocument {
    pub format: String,
    pub version: u32,
    pub source_file: String,
    pub instance_count: usize,
    pub parts: Vec<ScenePart>,
    pub script_count: usize,
    pub warnings: Vec<String>,
}

pub fn import_place(path: &Path) -> Result<SceneDocument> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    let input = BufReader::new(
        File::open(path).with_context(|| format!("Cannot open {}", path.display()))?,
    );

    let dom: WeakDom = match extension.as_str() {
        "rbxl" => rbx_binary::from_reader(input).context("Could not decode the binary RBXL file")?,
        "rbxlx" => {
            rbx_xml::from_reader_default(input).context("Could not decode the XML RBXLX file")?
        }
        _ => bail!("Unsupported file extension. Choose an .rbxl or .rbxlx file."),
    };

    let mut parts = Vec::new();
    let mut script_count = 0usize;
    let mut instance_count = 0usize;
    let mut mesh_count = 0usize;
    let mut terrain_count = 0usize;
    let mut warnings = Vec::new();

    for instance in dom.descendants() {
        instance_count += 1;
        let class_name = instance.class.as_str();

        if matches!(class_name, "Script" | "LocalScript" | "ModuleScript") {
            script_count += 1;
        }

        if class_name == "Terrain" {
            terrain_count += 1;
        }

        if PART_CLASSES.contains(&class_name) {
            let position = read_position(instance);
            let size = read_vector3(instance, "Size").unwrap_or([4.0, 1.0, 2.0]);
            let color = read_color(instance).unwrap_or([0.64, 0.64, 0.67]);
            let transparency = read_number(instance, "Transparency")
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);

            if matches!(class_name, "MeshPart" | "UnionOperation" | "WedgePart" | "CornerWedgePart" | "TrussPart") {
                mesh_count += 1;
            }

            parts.push(ScenePart {
                name: instance.name.clone(),
                class_name: class_name.to_owned(),
                position,
                size: sanitize_size(size),
                color: color.map(|channel| channel.clamp(0.0, 1.0)),
                transparency,
                anchored: read_bool(instance, "Anchored").unwrap_or(false),
                can_collide: read_bool(instance, "CanCollide").unwrap_or(true),
            });
        }
    }

    if parts.is_empty() {
        warnings.push("No supported BasePart objects were found in this place.".to_owned());
    }
    if script_count > 0 {
        warnings.push(format!(
            "{script_count} Luau script(s) were found but are not executed by this first runtime."
        ));
    }
    if mesh_count > 0 {
        warnings.push(format!(
            "{mesh_count} mesh/union/special part(s) are currently shown as simple boxes."
        ));
    }
    if terrain_count > 0 {
        warnings.push(
            "Terrain voxel data is detected but is not rendered by the first runtime.".to_owned(),
        );
    }
    if !parts.is_empty() {
        warnings.push(
            "Part rotation, textures, decals, Roblox lighting and advanced materials are not yet transferred."
                .to_owned(),
        );
    }

    let source_file = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("place")
        .to_owned();

    Ok(SceneDocument {
        format: "RBX2EXE-scene".to_owned(),
        version: 1,
        source_file,
        instance_count,
        parts,
        script_count,
        warnings,
    })
}

fn property<'a>(
    instance: &'a rbx_dom_weak::Instance,
    property_name: &str,
) -> Option<&'a Variant> {
    instance
        .properties
        .iter()
        .find(|(name, _)| name.as_str() == property_name)
        .map(|(_, value)| value)
}

fn read_position(instance: &rbx_dom_weak::Instance) -> [f32; 3] {
    match property(instance, "CFrame") {
        Some(Variant::CFrame(cframe)) => [
            finite_or_zero(cframe.position.x),
            finite_or_zero(cframe.position.y),
            finite_or_zero(cframe.position.z),
        ],
        _ => read_vector3(instance, "Position").unwrap_or([0.0, 0.0, 0.0]),
    }
}

fn read_vector3(instance: &rbx_dom_weak::Instance, name: &str) -> Option<[f32; 3]> {
    match property(instance, name)? {
        Variant::Vector3(value) => Some([
            finite_or_zero(value.x),
            finite_or_zero(value.y),
            finite_or_zero(value.z),
        ]),
        _ => None,
    }
}

fn read_color(instance: &rbx_dom_weak::Instance) -> Option<[f32; 3]> {
    match property(instance, "Color")? {
        Variant::Color3(value) => Some([value.r, value.g, value.b]),
        Variant::Color3uint8(value) => Some([
            value.r as f32 / 255.0,
            value.g as f32 / 255.0,
            value.b as f32 / 255.0,
        ]),
        _ => None,
    }
}

fn read_number(instance: &rbx_dom_weak::Instance, name: &str) -> Option<f32> {
    match property(instance, name)? {
        Variant::Float32(value) => Some(*value),
        Variant::Float64(value) => Some(*value as f32),
        Variant::Int32(value) => Some(*value as f32),
        Variant::Int64(value) => Some(*value as f32),
        _ => None,
    }
}

fn read_bool(instance: &rbx_dom_weak::Instance, name: &str) -> Option<bool> {
    match property(instance, name)? {
        Variant::Bool(value) => Some(*value),
        _ => None,
    }
}

fn sanitize_size(size: [f32; 3]) -> [f32; 3] {
    size.map(|value| {
        if value.is_finite() {
            value.abs().clamp(0.05, 100_000.0)
        } else {
            1.0
        }
    })
}

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-1_000_000.0, 1_000_000.0)
    } else {
        0.0
    }
}
