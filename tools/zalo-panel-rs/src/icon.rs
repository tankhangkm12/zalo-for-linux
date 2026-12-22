use crate::config::{
    applications_dir, avatars_dir, home_dir, icons_dir, profile_xdg_cache, profile_xdg_config,
    profile_xdg_data, resolve_launch_binary, Profile,
};
use gtk::gdk_pixbuf::{InterpType, Pixbuf};
use base64::Engine;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const AVATAR_SIZE: i32 = 256;

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Center-crop and resize an image to 256x256, then encode compactly (JPEG/PNG ~15-40 KB)
/// so SVG icons never bloat to megabytes.
pub fn encode_compact_avatar(path: &Path) -> Option<(String, &'static str)> {
    let pb = Pixbuf::from_file(path).ok()?;
    let w = pb.width();
    let h = pb.height();
    if w <= 0 || h <= 0 {
        return None;
    }

    let side = w.min(h);
    let x = (w - side) / 2;
    let y = (h - side) / 2;
    let cropped = pb.new_subpixbuf(x, y, side, side);
    let scaled = cropped.scale_simple(AVATAR_SIZE, AVATAR_SIZE, InterpType::Bilinear)?;

    // Use JPEG quality 88 for opaque photos (~12-25 KB), PNG compression 9 if alpha channel exists
    let (bytes, mime) = if scaled.has_alpha() {
        if let Ok(png) = scaled.save_to_bufferv("png", &[("compression", "9")]) {
            if png.len() <= 65_000 {
                (png, "image/png")
            } else if let Ok(jpg) = scaled.save_to_bufferv("jpeg", &[("quality", "88")]) {
                (jpg, "image/jpeg")
            } else {
                (png, "image/png")
            }
        } else {
            return None;
        }
    } else if let Ok(jpg) = scaled.save_to_bufferv("jpeg", &[("quality", "88")]) {
        (jpg, "image/jpeg")
    } else if let Ok(png) = scaled.save_to_bufferv("png", &[("compression", "9")]) {
        (png, "image/png")
    } else {
        return None;
    };

    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Some((b64, mime))
}

/// Copy & pre-shrink a user-selected avatar into ~/.config/zalo-panel/avatars/zalo-<id>.png
pub fn import_avatar(profile_id: &str, src: &Path) -> Option<PathBuf> {
    fs::create_dir_all(avatars_dir()).ok()?;
    let pb = Pixbuf::from_file(src).ok()?;
    let w = pb.width();
    let h = pb.height();
    let side = w.min(h);
    let cropped = pb.new_subpixbuf((w - side) / 2, (h - side) / 2, side, side);
    let scaled = cropped.scale_simple(AVATAR_SIZE, AVATAR_SIZE, InterpType::Bilinear)?;
    let dest = avatars_dir().join(format!("zalo-{profile_id}.png"));
    scaled
        .savev(&dest, "png", &[("compression", "9")])
        .ok()?;
    Some(dest)
}

pub fn profile_icon_path(id: &str) -> PathBuf {
    icons_dir().join(format!("zalo-{id}.svg"))
}

pub fn build_profile_icon(profile: &Profile) -> std::io::Result<PathBuf> {
    fs::create_dir_all(icons_dir())?;
    let out = profile_icon_path(&profile.id);
    let color = xml_escape(if profile.color.is_empty() {
        "#0068FF"
    } else {
        &profile.color
    });
    let badge = xml_escape(if profile.badge.is_empty() {
        &profile.id
    } else {
        &profile.badge
    });

    let svg = if !profile.avatar.is_empty() && Path::new(&profile.avatar).is_file() {
        if let Some((b64, mime)) = encode_compact_avatar(Path::new(&profile.avatar)) {
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">
  <defs>
    <clipPath id="c"><circle cx="128" cy="128" r="112"/></clipPath>
  </defs>
  <circle cx="128" cy="128" r="120" fill="{color}"/>
  <image href="data:{mime};base64,{b64}" x="16" y="16" width="224" height="224" preserveAspectRatio="xMidYMid slice" clip-path="url(#c)"/>
  <circle cx="128" cy="128" r="114" fill="none" stroke="{color}" stroke-width="8"/>
  <circle cx="204" cy="204" r="42" fill="#FFFFFF"/>
  <circle cx="204" cy="204" r="36" fill="#0068FF"/>
  <text x="204" y="218" text-anchor="middle" font-family="Sans" font-weight="800" font-size="42" fill="#FFFFFF">Z</text>
</svg>"##
            )
        } else {
            default_badge_svg(&color, &badge)
        }
    } else {
        default_badge_svg(&color, &badge)
    };

    fs::write(&out, svg)?;
    Ok(out)
}

fn default_badge_svg(color: &str, badge: &str) -> String {
    let font_size = if badge.chars().count() <= 1 { 46 } else { 34 };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">
  <rect x="12" y="12" width="232" height="232" rx="56" fill="#0068FF"/>
  <circle cx="128" cy="120" r="70" fill="#FFFFFF"/>
  <polygon points="88,168 72,204 114,184" fill="#FFFFFF"/>
  <text x="128" y="142" text-anchor="middle" font-family="Sans" font-weight="800" font-size="78" fill="#0068FF">Z</text>
  <circle cx="204" cy="204" r="44" fill="#FFFFFF"/>
  <circle cx="204" cy="204" r="38" fill="{color}"/>
  <text x="204" y="220" text-anchor="middle" font-family="Sans" font-weight="800" font-size="{font_size}" fill="#FFFFFF">{badge}</text>
</svg>"##
    )
}

/// Ensure hidden zalo.desktop exists so COSMIC Dock maps Wayland app_id="zalo" to the official Zalo icon.
pub fn ensure_zalo_base_desktop() {
    let _ = fs::create_dir_all(applications_dir());
    let base_desktop = applications_dir().join("zalo.desktop");
    let icon = icons_dir().join("zalo.svg");
    let bin = home_dir().join(".local/bin/zalo-panel");
    let content = format!(
        "[Desktop Entry]
Type=Application
Name=Zalo
Icon={}
Exec={}
StartupWMClass=zalo
NoDisplay=true
Categories=Network;InstantMessaging;
",
        icon.display(),
        bin.display()
    );
    let _ = fs::write(base_desktop, content);
}

pub fn gpu_flags(gpu_accel: bool) -> &'static [&'static str] {
    if gpu_accel {
        &[
            "--enable-gpu-rasterization",
            "--enable-zero-copy",
            "--enable-features=VaapiVideoDecodeLinuxGL",
        ]
    } else {
        &[]
    }
}

pub fn write_profile_desktop(profile: &Profile) -> std::io::Result<()> {
    fs::create_dir_all(applications_dir())?;
    let desktop_path = applications_dir().join(format!("zalo-{}.desktop", profile.id));
    if !profile.standalone_app {
        let _ = fs::remove_file(desktop_path);
        refresh_desktop_db();
        return Ok(());
    }

    let icon_path = profile_icon_path(&profile.id);
    if !icon_path.is_file() {
        let _ = build_profile_icon(profile);
    }

    let bin = resolve_launch_binary(&profile.appimage);
    let ozone = if profile.ozone.is_empty() {
        "wayland"
    } else {
        &profile.ozone
    };
    let wm_class = format!("zalo-{}", profile.id);
    let extra_gpu = gpu_flags(profile.gpu_accel).join(" ");
    let extra_part = if extra_gpu.is_empty() {
        String::new()
    } else {
        format!(" {extra_gpu}")
    };

    let exec_line = if profile.use_default_data {
        format!(r#""{bin}" --ozone-platform={ozone} --class={wm_class}{extra_part} %U"#)
    } else {
        let cfg = profile_xdg_config(&profile.id);
        let dat = profile_xdg_data(&profile.id);
        let cac = profile_xdg_cache(&profile.id);
        format!(
            r#"env XDG_CONFIG_HOME="{}" XDG_DATA_HOME="{}" XDG_CACHE_HOME="{}" "{bin}" --ozone-platform={ozone} --class={wm_class}{extra_part} %U"#,
            cfg.display(),
            dat.display(),
            cac.display()
        )
    };

    let mime = if profile.use_default_data {
        "MimeType=x-scheme-handler/zalo;
"
    } else {
        ""
    };

    let content = format!(
        "[Desktop Entry]
Name={}
Comment=Zalo for Linux — {}
Exec={}
Icon={}
Terminal=false
Type=Application
Categories=Network;InstantMessaging;
StartupWMClass={}
{}",
        profile.name,
        profile.name,
        exec_line,
        icon_path.display(),
        wm_class,
        mime
    );
    fs::write(desktop_path, content)?;
    refresh_desktop_db();
    Ok(())
}

pub fn remove_profile_desktop(id: &str) {
    let _ = fs::remove_file(applications_dir().join(format!("zalo-{id}.desktop")));
    let _ = fs::remove_file(profile_icon_path(id));
    refresh_desktop_db();
}

pub fn refresh_desktop_db() {
    let dir = applications_dir();
    std::thread::spawn(move || {
        let _ = Command::new("update-desktop-database").arg(dir).status();
    });
}
