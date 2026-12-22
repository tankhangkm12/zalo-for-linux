use crate::config::{
    home_dir, profile_xdg_cache, profile_xdg_config, profile_xdg_data, resolve_launch_binary,
    Profile,
};
use crate::icon::gpu_flags;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct ProcInfo {
    pub pid: i32,
    pub ppid: i32,
    pub cmd: String,
    pub xdg: String,
    pub mount: String,
}

fn extract_mount_dir(cmd: &str) -> String {
    if let Some(idx) = cmd.find("/tmp/.mount_Zalo") {
        let rest = &cmd[idx..];
        let end = rest
            .find(|c: char| c == '/' && rest[..rest.find(c).unwrap_or(0)].len() > 5 || c.is_whitespace())
            .unwrap_or(rest.len());
        // Simpler: slice after "/tmp/"
        let after_tmp = &rest[5..];
        let name_end = after_tmp
            .find(|c: char| c == '/' || c.is_whitespace())
            .unwrap_or(after_tmp.len());
        let _ = end;
        return format!("/tmp/{}", &after_tmp[..name_end]);
    }
    String::new()
}

/// Single-pass /proc scan for all Zalo-related processes.
pub fn scan_zalo_procs() -> HashMap<i32, ProcInfo> {
    let mut map = HashMap::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return map;
    };

    for entry in entries.flatten() {
        let fname = entry.file_name();
        let Some(s) = fname.to_str() else { continue };
        let Ok(pid) = s.parse::<i32>() else { continue };

        let proc_dir = entry.path();
        let Ok(raw_cmd) = fs::read(proc_dir.join("cmdline")) else {
            continue;
        };
        if raw_cmd.is_empty() {
            continue;
        }
        // Fast lowercase ASCII check before allocating String
        let lower_match = raw_cmd
            .windows(4)
            .any(|w| w.eq_ignore_ascii_case(b"zalo"));
        if !lower_match {
            continue;
        }

        let cmd: String = raw_cmd
            .iter()
            .map(|&b| if b == 0 { ' ' } else { b as char })
            .collect::<String>()
            .trim()
            .to_string();

        if cmd.contains("zalo_panel")
            || cmd.contains("zalo-panel")
            || cmd.contains("python3")
            || cmd.contains("cargo")
        {
            continue;
        }

        let mut ppid = 0;
        if let Ok(status) = fs::read_to_string(proc_dir.join("status")) {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("PPid:") {
                    ppid = rest.trim().parse::<i32>().unwrap_or(0);
                    break;
                }
            }
        }

        let mut xdg = String::new();
        if let Ok(env_bytes) = fs::read(proc_dir.join("environ")) {
            for chunk in env_bytes.split(|&b| b == 0) {
                if let Some(val) = chunk.strip_prefix(b"XDG_CONFIG_HOME=") {
                    xdg = String::from_utf8_lossy(val)
                        .trim_end_matches('/')
                        .to_string();
                    break;
                }
            }
        }

        let mount = extract_mount_dir(&cmd);
        map.insert(
            pid,
            ProcInfo {
                pid,
                ppid,
                cmd,
                xdg,
                mount,
            },
        );
    }

    map
}

/// Pure function to classify PIDs per profile from a scanned process table (unit-testable).
pub fn match_profile_pids(
    profile: &Profile,
    procs: &HashMap<i32, ProcInfo>,
    home: &Path,
) -> Vec<i32> {
    let wm_class = format!("zalo-{}", profile.id);
    let class_flag = format!("--class={wm_class}");
    let expected_xdg = home
        .join(".config")
        .join(&wm_class)
        .to_string_lossy()
        .to_string();
    let other_prefix = home.join(".config/zalo-").to_string_lossy().to_string();

    let mut anchors: HashSet<i32> = HashSet::new();
    for (&pid, info) in procs {
        if info.cmd.starts_with("dwarfs ") {
            continue;
        }
        let cmd_lower = info.cmd.to_lowercase();
        if profile.use_default_data {
            if info.xdg.starts_with(&other_prefix) || info.cmd.contains("/.config/zalo-") {
                continue;
            }
            if info.cmd.contains("--class=") && !info.cmd.contains(&class_flag) {
                continue;
            }
            if info.cmd.contains(&class_flag) {
                anchors.insert(pid);
            } else if !info.cmd.contains("--type=")
                && (cmd_lower.contains("/zalo") || cmd_lower.contains("zalo-"))
            {
                anchors.insert(pid);
            }
        } else if !info.cmd.contains("--type=")
            && (info.xdg == expected_xdg
                || info.cmd.contains(&class_flag)
                || info.cmd.contains(&format!("/{wm_class}"))
                || info.cmd.contains(&format!("={expected_xdg}")))
        {
            anchors.insert(pid);
        }
    }

    if anchors.is_empty() {
        return Vec::new();
    }

    let mut owned = anchors.clone();
    let mut owned_mounts: HashSet<String> = anchors
        .iter()
        .filter_map(|p| procs.get(p))
        .filter(|i| !i.mount.is_empty())
        .map(|i| i.mount.clone())
        .collect();

    loop {
        let mut changed = false;
        for (&pid, info) in procs {
            if owned.contains(&pid) {
                continue;
            }
            if owned.contains(&info.ppid)
                || (!info.mount.is_empty() && owned_mounts.contains(&info.mount))
            {
                owned.insert(pid);
                if !info.mount.is_empty() {
                    owned_mounts.insert(info.mount.clone());
                }
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let mut result: Vec<i32> = owned.into_iter().collect();
    result.sort_unstable();
    result
}

pub fn scan_all_profiles(profiles: &[Profile]) -> HashMap<String, Vec<i32>> {
    let procs = scan_zalo_procs();
    let home = home_dir();
    let mut out = HashMap::with_capacity(profiles.len());
    for p in profiles {
        out.insert(p.id.clone(), match_profile_pids(p, &procs, &home));
    }
    out
}

/// Symlink host desktop UI configs (dconf, gtk-3.0, gtk-4.0, cosmic) into isolated profile dir
/// so COSMIC window buttons (Minimize/Maximize/Close) and dark theme work identically.
pub fn ensure_desktop_ui_links(cfg_dir: &Path) {
    let host_cfg = home_dir().join(".config");
    for sub in ["dconf", "gtk-3.0", "gtk-4.0", "cosmic"] {
        let src = host_cfg.join(sub);
        let dst = cfg_dir.join(sub);
        if src.exists() && !dst.exists() && dst.symlink_metadata().is_err() {
            let _ = symlink(&src, &dst);
        }
    }
}

/// Launch Zalo cleanly detached via setsid -f (reparented to PID 1 -> zero zombie <defunct> processes).
pub fn launch_profile(profile: &Profile) {
    let bin = resolve_launch_binary(&profile.appimage);
    let ozone = if profile.ozone.is_empty() {
        "wayland"
    } else {
        &profile.ozone
    };
    let wm_class = format!("zalo-{}", profile.id);

    let mut cmd = Command::new("setsid");
    cmd.arg("-f")
        .arg(&bin)
        .arg(format!("--ozone-platform={ozone}"))
        .arg(format!("--class={wm_class}"));

    for flag in gpu_flags(profile.gpu_accel) {
        cmd.arg(flag);
    }

    if let Some(parent) = Path::new(&bin).parent() {
        let usr_lib = parent.join("usr/lib");
        if usr_lib.is_dir() {
            let existing = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
            let val = if existing.is_empty() {
                usr_lib.to_string_lossy().to_string()
            } else {
                format!("{}:{}", usr_lib.display(), existing)
            };
            cmd.env("LD_LIBRARY_PATH", val);
        }
    }

    if !profile.use_default_data {
        let cfg = profile_xdg_config(&profile.id);
        let dat = profile_xdg_data(&profile.id);
        let cac = profile_xdg_cache(&profile.id);
        let _ = fs::create_dir_all(&cfg);
        let _ = fs::create_dir_all(&dat);
        let _ = fs::create_dir_all(&cac);
        ensure_desktop_ui_links(&cfg);
        cmd.env("XDG_CONFIG_HOME", &cfg)
            .env("XDG_DATA_HOME", &dat)
            .env("XDG_CACHE_HOME", &cac);
    }

    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    // Spawn and immediately wait for setsid -f wrapper (exits in <1ms -> zero zombies!)
    if let Ok(mut child) = cmd.spawn() {
        let _ = child.wait();
    }
}

/// Stop all PIDs of a profile gracefully (SIGTERM -> 800ms -> SIGKILL escalation).
pub fn stop_profile_pids(pids: Vec<i32>) {
    if pids.is_empty() {
        return;
    }
    for &pid in &pids {
        unsafe {
            libc::kill(pid, libc::SIGTERM);
        }
    }
    let deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < deadline {
        let any_alive = pids
            .iter()
            .any(|&pid| Path::new(&format!("/proc/{pid}")).exists());
        if !any_alive {
            return;
        }
        thread::sleep(Duration::from_millis(80));
    }
    for &pid in &pids {
        if Path::new(&format!("/proc/{pid}")).exists() {
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_profile(id: &str, use_default: bool) -> Profile {
        Profile {
            id: id.into(),
            name: format!("Zalo {id}"),
            badge: id.into(),
            color: "#0068FF".into(),
            use_default_data: use_default,
            standalone_app: true,
            ozone: "wayland".into(),
            appimage: String::new(),
            avatar: String::new(),
            gpu_accel: true,
        }
    }

    #[test]
    fn test_zalo1_zygote_does_not_leak_to_zalo2() {
        let home = Path::new("/home/user");
        let p1 = mk_profile("1", false);
        let p2 = mk_profile("2", true);

        let mut procs = HashMap::new();
        // Zalo 1 main process + mount + zygote with empty XDG_CONFIG_HOME
        procs.insert(
            100,
            ProcInfo {
                pid: 100,
                ppid: 1,
                cmd: "/tmp/.mount_ZaloAAA/zalo --ozone-platform=wayland --class=zalo-1".into(),
                xdg: "/home/user/.config/zalo-1".into(),
                mount: "/tmp/.mount_ZaloAAA".into(),
            },
        );
        procs.insert(
            101,
            ProcInfo {
                pid: 101,
                ppid: 100,
                cmd: "/tmp/.mount_ZaloAAA/zalo --type=zygote --no-zygote-sandbox".into(),
                xdg: String::new(),
                mount: "/tmp/.mount_ZaloAAA".into(),
            },
        );
        procs.insert(
            102,
            ProcInfo {
                pid: 102,
                ppid: 1,
                cmd: "dwarfs /proc/self/fd/4 /tmp/.mount_ZaloAAA -f".into(),
                xdg: "/home/user/.config/zalo-1".into(),
                mount: "/tmp/.mount_ZaloAAA".into(),
            },
        );

        let r1 = match_profile_pids(&p1, &procs, home);
        let r2 = match_profile_pids(&p2, &procs, home);
        assert_eq!(r1, vec![100, 101, 102]);
        assert!(r2.is_empty(), "Zalo 2 must NOT match Zalo 1 zygote!");
    }

    #[test]
    fn test_lingering_dwarfs_does_not_mark_running() {
        let home = Path::new("/home/user");
        let p1 = mk_profile("1", false);
        let mut procs = HashMap::new();
        procs.insert(
            200,
            ProcInfo {
                pid: 200,
                ppid: 1,
                cmd: "dwarfs /proc/self/fd/4 /tmp/.mount_ZaloBBB -f".into(),
                xdg: "/home/user/.config/zalo-1".into(),
                mount: "/tmp/.mount_ZaloBBB".into(),
            },
        );
        assert!(match_profile_pids(&p1, &procs, home).is_empty());
    }

    #[test]
    fn test_unpacked_binary_two_profiles_isolated() {
        let home = Path::new("/home/user");
        let p1 = mk_profile("1", false);
        let p2 = mk_profile("2", true);
        let mut procs = HashMap::new();
        procs.insert(
            300,
            ProcInfo {
                pid: 300,
                ppid: 1,
                cmd: "/home/user/Applications/zalo-unpacked/zadark/zalo --ozone-platform=wayland --class=zalo-1".into(),
                xdg: "/home/user/.config/zalo-1".into(),
                mount: String::new(),
            },
        );
        procs.insert(
            301,
            ProcInfo {
                pid: 301,
                ppid: 300,
                cmd: "/home/user/Applications/zalo-unpacked/zadark/zalo --type=gpu-process".into(),
                xdg: String::new(),
                mount: String::new(),
            },
        );
        procs.insert(
            400,
            ProcInfo {
                pid: 400,
                ppid: 1,
                cmd: "/home/user/Applications/zalo-unpacked/zadark/zalo --ozone-platform=wayland --class=zalo-2".into(),
                xdg: String::new(),
                mount: String::new(),
            },
        );
        procs.insert(
            401,
            ProcInfo {
                pid: 401,
                ppid: 400,
                cmd: "/home/user/Applications/zalo-unpacked/zadark/zalo --type=renderer".into(),
                xdg: String::new(),
                mount: String::new(),
            },
        );

        assert_eq!(match_profile_pids(&p1, &procs, home), vec![300, 301]);
        assert_eq!(match_profile_pids(&p2, &procs, home), vec![400, 401]);
    }
}
