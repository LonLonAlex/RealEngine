"""Adapt the pinned rustudio-player checkout for the RealEngine Windows build."""
from pathlib import Path
import shutil
import sys

root = Path(sys.argv[1])
player = root / "crates/rustudio-player"
def replace(path, old, new):
    text = path.read_text(encoding="utf8")
    if text.count(old) != 1:
        raise ValueError(f"Unexpected Rustudio revision in {path}")
    path.write_text(text.replace(old, new), encoding="utf8")

replace(player / "src/player_app.rs", "    let argv: Vec<String> = std::env::args().collect();",
        """    run_with_args(std::env::args().collect())
}

// RealEngine, 2026-12-26: accept the bundled place without respawning the player.
pub fn run_with_args(argv: Vec<String>) -> eframe::Result<()> {""")
replace(player / "Cargo.toml", "[dependencies]", '[dependencies]\nrfd = "0.15"\ntempfile = "3"')
lock = root / "Cargo.lock"
block = lock.read_text(encoding="utf8").split('name = "rustudio-player"\n')[1].split('[[package]]')[0]
replace(lock, block, block.replace(' "rmp-serde",', ' "rfd",\n "rmp-serde",').replace(' "tokio",', ' "tempfile",\n "tokio",'))
shutil.copyfile(Path(__file__).with_name("main.rs"), player / "src/main.rs")
