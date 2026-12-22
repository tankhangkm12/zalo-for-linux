use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

fn default_true() -> bool {
    true
}

fn default_ozone() -> String {
    "wayland".to_string()
}

fn default_color() -> String {
    "#0068FF".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub badge: String,
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default)]
    pub use_default_data: bool,
    #[serde(default = "default_true")]
    pub standalone_app: bool,
    #[serde(default = "default_ozone")]
    pub ozone: String,
    #[serde(default)]
    pub appimage: String,
    #[serde(default)]
    pub avatar: String,
    #[serde(default = "default_true")]
    pub gpu_accel: bool,
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/home/tankhangkm12"))
}

pub fn config_dir() -> PathBuf {
    home_dir().join(".config/zalo-panel")
}

pub fn profiles_path() -> PathBuf {
    config_dir().join("profiles.json")
}

pub fn avatars_dir() -> PathBuf {
    config_dir().join("avatars")
}

pub fn applications_dir() -> PathBuf {
    home_dir().join(".local/share/applications")
}

pub fn icons_dir() -> PathBuf {
    home_dir().join(".local/share/icons/hicolor/scalable/apps")
}

pub fn apps_dir() -> PathBuf {
    home_dir().join("Applications")
}

pub fn unpacked_dir() -> PathBuf {
    apps_dir().join("zalo-unpacked")
}

pub fn available_appimages() -> Vec<PathBuf> {
    let mut list = Vec::new();
    if let Ok(entries) = fs::read_dir(apps_dir()) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("Zalo-") && name.ends_with(".AppImage") {
                    list.push(p);
                }
            }
        }
    }
    list.sort();
    list
}

pub fn default_appimage() -> String {
    let imgs = available_appimages();
    if let Some(z) = imgs.iter().find(|p| p.to_string_lossy().contains("ZaDark")) {
        return z.to_string_lossy().to_string();
    }
    imgs.first()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| {
            apps_dir()
                .join("Zalo-26.12.10+ZaDark-26.3-e4dba2b-x86_64.AppImage")
                .to_string_lossy()
                .to_string()
        })
}

/// Prefer unpacked AppDir's AppRun for instant launch & zero DwarFS FUSE overhead,
/// while keeping the exact official binary and Zalo API untouched.
pub fn resolve_launch_binary(appimage: &str) -> String {
    let lower = appimage.to_lowercase();
    let unpacked_key = if lower.contains("zadark") {
        Some("zadark")
    } else if lower.contains("original") {
        Some("original")
    } else {
        None
    };

    if let Some(key) = unpacked_key {
        let apprun = unpacked_dir().join(key).join("AppRun");
        if apprun.is_file() {
            return apprun.to_string_lossy().to_string();
        }
    }

    if !appimage.is_empty() && Path::new(appimage).is_file() {
        appimage.to_string()
    } else {
        default_appimage()
    }
}

pub fn load_profiles() -> Vec<Profile> {
    let p = profiles_path();
    if let Ok(raw) = fs::read_to_string(&p) {
        if let Ok(list) = serde_json::from_str::<Vec<Profile>>(&raw) {
            return list;
        }
    }
    Vec::new()
}

pub fn save_profiles(profiles: &[Profile]) -> std::io::Result<()> {
    fs::create_dir_all(config_dir())?;
    let json = serde_json::to_string_pretty(profiles)?;
    let tmp = profiles_path().with_extension("json.tmp");
    fs::write(&tmp, json)?;
    fs::rename(&tmp, profiles_path())?;
    Ok(())
}

pub fn next_profile_id(profiles: &[Profile]) -> String {
    let max_id = profiles
        .iter()
        .filter_map(|p| p.id.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    (max_id + 1).to_string()
}

pub fn profile_xdg_config(id: &str) -> PathBuf {
    home_dir().join(".config").join(format!("zalo-{id}"))
}

pub fn profile_xdg_data(id: &str) -> PathBuf {
    home_dir().join(".local/share").join(format!("zalo-{id}"))
}

pub fn profile_xdg_cache(id: &str) -> PathBuf {
    home_dir().join(".cache").join(format!("zalo-{id}"))
}

pub const COLOR_CHOICES: &[(&str, &str)] = &[
    ("Xanh lá (#10B981)", "#10B981"),
    ("Cam (#F97316)", "#F97316"),
    ("Xanh Zalo (#0068FF)", "#0068FF"),
    ("Tím (#8B5CF6)", "#8B5CF6"),
    ("Hồng (#EC4899)", "#EC4899"),
    ("Đỏ (#EF4444)", "#EF4444"),
    ("Vàng (#EAB308)", "#EAB308"),
    ("Ngọc (#06B6D4)", "#06B6D4"),
];
