use std::fs;
use std::path::{Path, PathBuf};

/// The top folder of the workspace.
pub fn root() -> Result<PathBuf, String> {
    let current = std::env::current_dir().map_err(|error| error.to_string())?;
    current
        .ancestors()
        .find(|dir| dir.join("crates/engine").is_dir() && dir.join("games").is_dir())
        .map(Path::to_path_buf)
        .ok_or_else(|| "run this inside the engine folder".into())
}

/// Whether the name is usable as a package name and does not point outside the folder.
pub fn check_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let valid = chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if valid {
        Ok(())
    } else {
        Err(format!("`{name}` is not a valid name. Use lowercase letters, digits and `_`"))
    }
}

pub fn check_game(root: &Path, name: &str) -> Result<PathBuf, String> {
    check_name(name)?;
    let dir = root.join("games").join(name);
    if dir.join("Cargo.toml").is_file() {
        Ok(dir)
    } else {
        Err(format!("there is no game at games/{name}"))
    }
}

pub fn create(root: &Path, name: &str) -> Result<String, String> {
    check_name(name)?;
    let dir = root.join("games").join(name);
    if dir.exists() {
        return Err(format!("games/{name} already exists"));
    }
    let files = [
        ("Cargo.toml", include_str!("template/Cargo.toml.txt")),
        ("src/main.rs", include_str!("template/main.rs.txt")),
        ("src/lib.rs", include_str!("template/lib.rs.txt")),
        ("tests/play.rs", include_str!("template/play.rs.txt")),
        ("mobile.json", include_str!("template/mobile.json")),
        ("assets/main.scene.json", include_str!("template/main.scene.json")),
    ];
    let mut message = format!("Created games/{name}. See docs/guide.md for how to write a game.");
    for (path, text) in files {
        let file = dir.join(path);
        let parent = file.parent().ok_or("the file has no parent folder")?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        fs::write(&file, text.replace("GAME_NAME", name)).map_err(|error| error.to_string())?;
        message += &format!("\n  games/{name}/{path}");
    }
    Ok(message)
}
