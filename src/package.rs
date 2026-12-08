use crate::importer::SceneDocument;
use anyhow::{bail, Context, Result};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

const FOOTER_MAGIC: &[u8; 8] = b"RBX2EXE1";
const FOOTER_SIZE: u64 = 16;
const MAX_PACKAGE_SIZE: u64 = 1024 * 1024 * 1024;

pub fn build_standalone_exe(output_path: &Path, scene: &SceneDocument) -> Result<()> {
    let source_exe = std::env::current_exe().context("Cannot locate the RBX2EXE application")?;

    if source_exe == output_path {
        bail!("The output file cannot overwrite the running compiler.");
    }

    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Cannot create {}", parent.display()))?;
        }
    }

    let package = serde_json::to_vec(scene).context("Cannot serialize the scene package")?;
    if package.len() as u64 > MAX_PACKAGE_SIZE {
        bail!("The scene package is larger than the 1 GB safety limit.");
    }

    fs::copy(&source_exe, output_path)
        .with_context(|| format!("Cannot copy runtime to {}", output_path.display()))?;

    let mut output = OpenOptions::new()
        .append(true)
        .open(output_path)
        .with_context(|| format!("Cannot open {} for packaging", output_path.display()))?;

    output.write_all(&package)?;
    output.write_all(&(package.len() as u64).to_le_bytes())?;
    output.write_all(FOOTER_MAGIC)?;
    output.flush()?;

    Ok(())
}

pub fn read_embedded_scene() -> Result<Option<SceneDocument>> {
    let executable = std::env::current_exe().context("Cannot locate the running executable")?;
    read_scene_from_exe(&executable)
}

fn read_scene_from_exe(executable: &Path) -> Result<Option<SceneDocument>> {
    let mut file = File::open(executable)?;
    let file_length = file.metadata()?.len();

    if file_length < FOOTER_SIZE {
        return Ok(None);
    }

    file.seek(SeekFrom::End(-(FOOTER_SIZE as i64)))?;

    let mut footer = [0u8; FOOTER_SIZE as usize];
    file.read_exact(&mut footer)?;

    if &footer[8..16] != FOOTER_MAGIC {
        return Ok(None);
    }

    let package_length = u64::from_le_bytes(
        footer[0..8]
            .try_into()
            .context("Invalid package footer")?,
    );

    if package_length == 0
        || package_length > MAX_PACKAGE_SIZE
        || package_length > file_length.saturating_sub(FOOTER_SIZE)
    {
        bail!("The embedded scene package has an invalid size.");
    }

    let package_start = file_length - FOOTER_SIZE - package_length;
    file.seek(SeekFrom::Start(package_start))?;

    let mut package = vec![0u8; package_length as usize];
    file.read_exact(&mut package)?;

    let scene = serde_json::from_slice(&package).context("The embedded scene package is damaged")?;
    Ok(Some(scene))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::importer::{AvatarColors, SceneDocument};

    #[test]
    fn package_footer_magic_is_eight_bytes() {
        assert_eq!(FOOTER_MAGIC.len(), 8);
        assert_eq!(FOOTER_SIZE, 16);
    }

    #[test]
    fn scene_document_round_trips_as_json() {
        let scene = SceneDocument {
            format: "RBX2EXE-scene".to_owned(),
            version: 2,
            source_file: "test.rbxl".to_owned(),
            instance_count: 2,
            parts: Vec::new(),
            script_count: 0,
            spawn_position: [0.0, 3.0, 0.0],
            avatar_colors: AvatarColors::default(),
            has_saved_body_colors: false,
            warnings: Vec::new(),
        };

        let encoded = serde_json::to_vec(&scene).unwrap();
        let decoded: SceneDocument = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.source_file, "test.rbxl");
        assert_eq!(decoded.version, 2);
        assert_eq!(decoded.spawn_position, [0.0, 3.0, 0.0]);
    }
}
