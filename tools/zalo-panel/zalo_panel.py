#!/usr/bin/env python3
import base64
import glob
import json
import mimetypes
import os
import re
import shutil
import signal
import subprocess
import sys
from pathlib import Path

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gdk, Gio, GLib, Gtk

HOME = Path.home()
APPS_DIR = HOME / "Applications"
ICON_DIR = HOME / ".local/share/icons/hicolor/scalable/apps"
DESKTOP_DIR = HOME / ".local/share/applications"
CONFIG_DIR = HOME / ".config/zalo-panel"
AVATAR_DIR = CONFIG_DIR / "avatars"
PROFILES_FILE = CONFIG_DIR / "profiles.json"
BASE_ICON = ICON_DIR / "zalo.svg"

PALETTE = [
    ("Xanh lá", "#10B981"),
    ("Cam", "#F97316"),
    ("Xanh dương", "#3B82F6"),
    ("Tím", "#8B5CF6"),
    ("Hồng", "#EC4899"),
    ("Đỏ", "#EF4444"),
    ("Vàng", "#EAB308"),
    ("Ngọc", "#06B6D4"),
]


def find_appimages():
    if not APPS_DIR.is_dir():
        return []
    return sorted(
        [str(p) for p in APPS_DIR.glob("Zalo-*.AppImage") if p.is_file()],
        key=lambda p: (0 if "ZaDark" in p else 1, p),
    )


def default_appimage():
    imgs = find_appimages()
    return imgs[0] if imgs else str(APPS_DIR / "Zalo-26.12.10+ZaDark-26.3-e4dba2b-x86_64.AppImage")


def slugify(text):
    s = re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")
    return s or "profile"


def ensure_desktop_ui_links(cfg_dir):
    for name in ("dconf", "gtk-3.0", "gtk-4.0", "cosmic"):
        src = HOME / ".config" / name
        dst = Path(cfg_dir) / name
        if src.exists() and not dst.exists() and not dst.is_symlink():
            try:
                dst.symlink_to(src)
            except OSError:
                pass


def make_avatar_logo_svg(avatar_path, color_hex, out_path):
    ICON_DIR.mkdir(parents=True, exist_ok=True)
    raw = Path(avatar_path).read_bytes()
    mime, _ = mimetypes.guess_type(str(avatar_path))
    if not mime or not mime.startswith("image/"):
        mime = "image/png"
    b64 = base64.b64encode(raw).decode("ascii")
    svg = f'''<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 512 512">
  <defs>
    <clipPath id="avatarClip">
      <circle cx="256" cy="256" r="228"/>
    </clipPath>
  </defs>
  <circle cx="256" cy="256" r="240" fill="{color_hex}"/>
  <image href="data:{mime};base64,{b64}" x="28" y="28" width="456" height="456" preserveAspectRatio="xMidYMid slice" clip-path="url(#avatarClip)"/>
  <circle cx="256" cy="256" r="228" fill="none" stroke="{color_hex}" stroke-width="14"/>
  <circle cx="404" cy="404" r="78" fill="#0068FF" stroke="#FFFFFF" stroke-width="14"/>
  <text x="404" y="428" text-anchor="middle" font-family="sans-serif" font-weight="800" font-size="72" fill="#FFFFFF">Z</text>
</svg>
'''
    Path(out_path).write_text(svg, encoding="utf-8")
    return str(out_path)


def make_badged_svg(badge_text, color_hex, out_path):
    ICON_DIR.mkdir(parents=True, exist_ok=True)
    if not BASE_ICON.is_file():
        return "zalo"
    base_svg = BASE_ICON.read_text(encoding="utf-8")
    idx = base_svg.rfind("</svg>")
    if idx == -1:
        return str(BASE_ICON)
    label = (badge_text or "Z")[:2].upper()
    font_size = 140 if len(label) == 1 else 104
    y_pos = 440 if len(label) == 1 else 428
    badge = (
        f'    <g id="badge-{label}">\n'
        f'        <circle cx="392" cy="392" r="104" fill="{color_hex}" stroke="#FFFFFF" stroke-width="18"/>\n'
        f'        <text x="392" y="{y_pos}" text-anchor="middle" font-family="sans-serif" '
        f'font-weight="800" font-size="{font_size}" fill="#FFFFFF">{label}</text>\n'
        f"    </g>\n</svg>\n"
    )
    Path(out_path).write_text(base_svg[:idx] + badge, encoding="utf-8")
    return str(out_path)


def build_profile_icon(profile):
    pid = profile["id"]
    icon_path = ICON_DIR / f"zalo-{pid}.svg"
    avatar = profile.get("avatar")
    if avatar and Path(avatar).is_file():
        return make_avatar_logo_svg(avatar, profile.get("color", "#0068FF"), icon_path)
    return make_badged_svg(profile.get("badge", pid[:2]), profile.get("color", "#3B82F6"), icon_path)


def refresh_desktop_db():
    if shutil.which("update-desktop-database"):
        subprocess.run(["update-desktop-database", str(DESKTOP_DIR)], check=False)


def sync_profile_desktop(profile):
    DESKTOP_DIR.mkdir(parents=True, exist_ok=True)
    pid = profile["id"]
    wm_class = f"zalo-{pid}"
    icon_str = build_profile_icon(profile)
    desk_path = DESKTOP_DIR / f"zalo-{pid}.desktop"

    if not profile.get("standalone_app", True):
        if desk_path.exists():
            desk_path.unlink()
            refresh_desktop_db()
        return icon_str, None

    app_path = profile.get("appimage") or default_appimage()
    ozone = profile.get("ozone", "wayland")
    flags = f"--ozone-platform={ozone} --class={wm_class}"

    if profile.get("use_default_data", False):
        exec_line = f'"{app_path}" {flags} %U'
        mime_line = "MimeType=x-scheme-handler/zalo;\n"
    else:
        cfg = HOME / ".config" / f"zalo-{pid}"
        dat = HOME / ".local/share" / f"zalo-{pid}"
        cac = HOME / ".cache" / f"zalo-{pid}"
        for d in (cfg, dat, cac):
            d.mkdir(parents=True, exist_ok=True)
        ensure_desktop_ui_links(cfg)
        exec_line = (
            f'env XDG_CONFIG_HOME="{cfg}" XDG_DATA_HOME="{dat}" XDG_CACHE_HOME="{cac}" '
            f'"{app_path}" {flags} %U'
        )
        mime_line = ""

    name = profile.get("name", f"Zalo {pid}")
    content = (
        "[Desktop Entry]\n"
        f"Name={name}\n"
        f"Comment=Zalo for Linux — {name}\n"
        f"Exec={exec_line}\n"
        f"Icon={icon_str}\n"
        "Terminal=false\n"
        "Type=Application\n"
        "Categories=Network;InstantMessaging;\n"
        f"StartupWMClass={wm_class}\n"
        f"{mime_line}"
    )
    desk_path.write_text(content, encoding="utf-8")
    refresh_desktop_db()
    return icon_str, str(desk_path)


def find_profile_pids(profile):
    pid_str = profile["id"]
    wm_class = f"zalo-{pid_str}"
    use_default = profile.get("use_default_data", False)
    expected_xdg = str(HOME / ".config" / f"zalo-{pid_str}")
    other_prefix = str(HOME / ".config" / "zalo-")
    nul_b = bytes([0])
    nul_s = chr(0)
    mount_re = re.compile(r"(/tmp/[.]mount_Zalo[^/ 	]+)")

    # Scan all Zalo-related processes once
    procs = {}
    for proc in glob.glob("/proc/[0-9]*"):
        try:
            pid = int(os.path.basename(proc))
            raw = Path(proc, "cmdline").read_bytes()
            if b"zalo" not in raw.lower():
                continue
            cmd = raw.replace(nul_b, b" ").decode("utf-8", "ignore").strip()
            if not cmd or "zalo_panel" in cmd or "python3" in cmd:
                continue
            ppid = 0
            try:
                for line in Path(proc, "status").read_text(encoding="utf-8", errors="ignore").splitlines():
                    if line.startswith("PPid:"):
                        ppid = int(line.split(":", 1)[1].strip())
                        break
            except OSError:
                pass
            xdg_val = ""
            try:
                env_raw = Path(proc, "environ").read_bytes().decode("utf-8", "ignore")
                for entry in env_raw.split(nul_s):
                    if entry.startswith("XDG_CONFIG_HOME="):
                        xdg_val = entry.split("=", 1)[1].rstrip("/")
                        break
            except OSError:
                pass
            m = mount_re.search(cmd)
            mount_dir = m.group(1) if m else ""
            procs[pid] = {
                "cmd": cmd,
                "ppid": ppid,
                "xdg": xdg_val,
                "mount": mount_dir,
            }
        except (OSError, ValueError):
            continue

    # 1. Identify anchor (root/main) PIDs belonging strictly to this profile
    anchor_pids = set()
    for pid, info in procs.items():
        cmd = info["cmd"]
        xdg = info["xdg"]
        if use_default:
            if xdg.startswith(other_prefix) or "/.config/zalo-" in cmd:
                continue
            if "--class=" in cmd and f"--class={wm_class}" not in cmd:
                continue
            if f"--class={wm_class}" in cmd:
                anchor_pids.add(pid)
            elif "--type=" not in cmd and not cmd.startswith("dwarfs "):
                # Fallback for default Zalo launched outside Zalo Panel (no --class=)
                if "/zalo" in cmd.lower() or "zalo-" in cmd.lower():
                    anchor_pids.add(pid)
        else:
            if cmd.startswith("dwarfs "):
                continue
            if (
                xdg == expected_xdg
                or f"--class={wm_class}" in cmd
                or f"/{wm_class}" in cmd
                or f"={expected_xdg}" in cmd
            ):
                anchor_pids.add(pid)

    if not anchor_pids:
        return []

    # 2. Expand to descendants and processes sharing the exact same AppImage mount dir
    owned_pids = set(anchor_pids)
    owned_mounts = {procs[p]["mount"] for p in anchor_pids if procs[p]["mount"]}

    changed = True
    while changed:
        changed = False
        for pid, info in procs.items():
            if pid in owned_pids:
                continue
            if info["ppid"] in owned_pids or (info["mount"] and info["mount"] in owned_mounts):
                owned_pids.add(pid)
                if info["mount"]:
                    owned_mounts.add(info["mount"])
                changed = True

    return sorted(owned_pids)


def is_profile_running(profile):
    return bool(find_profile_pids(profile))


def kill_profile(profile):
    pids = find_profile_pids(profile)
    for p in pids:
        try:
            os.kill(p, signal.SIGTERM)
        except OSError:
            pass
    if not pids:
        return
    import time
    time.sleep(0.8)
    for p in find_profile_pids(profile):
        try:
            os.kill(p, signal.SIGKILL)
        except OSError:
            pass


def launch_profile(profile):
    pid = profile["id"]
    wm_class = f"zalo-{pid}"
    app_path = profile.get("appimage") or default_appimage()
    ozone = profile.get("ozone", "wayland")
    env = os.environ.copy()
    if not profile.get("use_default_data", False):
        cfg = HOME / ".config" / f"zalo-{pid}"
        dat = HOME / ".local/share" / f"zalo-{pid}"
        cac = HOME / ".cache" / f"zalo-{pid}"
        for d in (cfg, dat, cac):
            d.mkdir(parents=True, exist_ok=True)
        ensure_desktop_ui_links(cfg)
        env["XDG_CONFIG_HOME"] = str(cfg)
        env["XDG_DATA_HOME"] = str(dat)
        env["XDG_CACHE_HOME"] = str(cac)
    subprocess.Popen(
        [app_path, f"--ozone-platform={ozone}", f"--class={wm_class}"],
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
    )


def load_profiles():
    CONFIG_DIR.mkdir(parents=True, exist_ok=True)
    if PROFILES_FILE.is_file():
        try:
            data = json.loads(PROFILES_FILE.read_text(encoding="utf-8"))
            if isinstance(data, list):
                return data
        except Exception:
            pass
    app_img = default_appimage()
    initial = [
        {
            "id": "1",
            "name": "Zalo 1",
            "badge": "1",
            "color": "#10B981",
            "avatar": "",
            "use_default_data": False,
            "standalone_app": True,
            "ozone": "wayland",
            "appimage": app_img,
        },
        {
            "id": "2",
            "name": "Zalo 2",
            "badge": "2",
            "color": "#F97316",
            "avatar": "",
            "use_default_data": True,
            "standalone_app": True,
            "ozone": "wayland",
            "appimage": app_img,
        },
    ]
    save_profiles(initial)
    return initial


def save_profiles(profiles):
    CONFIG_DIR.mkdir(parents=True, exist_ok=True)
    PROFILES_FILE.write_text(json.dumps(profiles, ensure_ascii=False, indent=2), encoding="utf-8")


class ZaloPanelWindow(Adw.ApplicationWindow):
    def __init__(self, app):
        super().__init__(application=app, title="Zalo Panel")
        self.set_default_size(680, 520)
        self.profiles = load_profiles()

        css = Gtk.CssProvider()
        css.load_from_data(b"""
            .zalo-card {
                background-color: alpha(@window_fg_color, 0.06);
                border-radius: 16px;
                padding: 14px 12px 12px 12px;
                border: 1px solid alpha(@window_fg_color, 0.08);
            }
            .zalo-card:hover {
                background-color: alpha(@window_fg_color, 0.10);
            }
            .card-title {
                font-size: 15px;
                font-weight: 700;
            }
            .status-on {
                color: #10B981;
                font-size: 12px;
                font-weight: 600;
            }
            .status-off {
                opacity: 0.6;
                font-size: 12px;
            }
            .icon-launch-btn {
                padding: 6px;
                border-radius: 999px;
                background: transparent;
            }
            .icon-launch-btn:hover {
                background-color: alpha(@window_fg_color, 0.08);
            }
        """)
        Gtk.StyleContext.add_provider_for_display(
            Gdk.Display.get_default(), css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
        )

        toolbar_view = Adw.ToolbarView()
        self.set_content(toolbar_view)

        header = Adw.HeaderBar()
        header.set_title_widget(Adw.WindowTitle(title="Zalo Panel", subtitle="Bấm vào icon để mở tài khoản Zalo"))

        add_btn = Gtk.Button(label="+ Thêm Zalo")
        add_btn.add_css_class("suggested-action")
        add_btn.connect("clicked", self.on_add_clicked)
        header.pack_end(add_btn)

        refresh_btn = Gtk.Button(icon_name="view-refresh-symbolic")
        refresh_btn.set_tooltip_text("Cập nhật trạng thái")
        refresh_btn.connect("clicked", lambda *_: self.rebuild_grid())
        header.pack_start(refresh_btn)

        toolbar_view.add_top_bar(header)

        self.toast_overlay = Adw.ToastOverlay()
        toolbar_view.set_content(self.toast_overlay)

        scroll = Gtk.ScrolledWindow()
        scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.toast_overlay.set_child(scroll)

        self.flow = Gtk.FlowBox()
        self.flow.set_valign(Gtk.Align.START)
        self.flow.set_selection_mode(Gtk.SelectionMode.NONE)
        self.flow.set_homogeneous(True)
        self.flow.set_min_children_per_line(2)
        self.flow.set_max_children_per_line(4)
        self.flow.set_row_spacing(14)
        self.flow.set_column_spacing(14)
        self.flow.set_margin_top(18)
        self.flow.set_margin_bottom(18)
        self.flow.set_margin_start(18)
        self.flow.set_margin_end(18)
        scroll.set_child(self.flow)

        self.rebuild_grid()
        GLib.timeout_add_seconds(4, self._periodic_refresh)

    def _periodic_refresh(self):
        self.rebuild_grid()
        return True

    def notify(self, msg):
        self.toast_overlay.add_toast(Adw.Toast(title=msg, timeout=3))

    def rebuild_grid(self):
        while True:
            child = self.flow.get_first_child()
            if child is None:
                break
            self.flow.remove(child)

        if not self.profiles:
            empty = Adw.StatusPage(
                title="Chưa có tài khoản Zalo nào",
                description="Bấm '+ Thêm Zalo' ở góc trên bên phải để tạo hồ sơ mới.",
                icon_name="system-users-symbolic",
            )
            self.flow.append(empty)
            return

        for prof in self.profiles:
            running = is_profile_running(prof)
            icon_path = ICON_DIR / f"zalo-{prof['id']}.svg"
            if not icon_path.is_file():
                build_profile_icon(prof)

            card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            card.add_css_class("zalo-card")
            card.set_size_request(160, 200)

            icon_btn = Gtk.Button()
            icon_btn.add_css_class("icon-launch-btn")
            icon_btn.set_halign(Gtk.Align.CENTER)
            icon_btn.set_tooltip_text(f"Bấm để mở {prof.get('name', 'Zalo')}")
            img = Gtk.Image.new_from_file(str(icon_path))
            img.set_pixel_size(84)
            icon_btn.set_child(img)
            icon_btn.connect("clicked", self.on_launch_clicked, prof)
            card.append(icon_btn)

            name_lbl = Gtk.Label(label=prof.get("name", f"Zalo {prof['id']}"))
            name_lbl.add_css_class("card-title")
            name_lbl.set_ellipsize(3)
            name_lbl.set_max_width_chars(16)
            card.append(name_lbl)

            st_lbl = Gtk.Label(label="● Đang chạy" if running else "○ Chưa mở")
            st_lbl.add_css_class("status-on" if running else "status-off")
            card.append(st_lbl)

            act = Gtk.Box(spacing=6, halign=Gtk.Align.CENTER)
            act.set_margin_top(4)

            open_btn = Gtk.Button(label="Mở")
            if not running:
                open_btn.add_css_class("suggested-action")
            open_btn.connect("clicked", self.on_launch_clicked, prof)
            act.append(open_btn)

            if running:
                stop_btn = Gtk.Button(icon_name="process-stop-symbolic")
                stop_btn.set_tooltip_text("Tắt hẳn tiến trình Zalo này")
                stop_btn.connect("clicked", self.on_kill_clicked, prof)
                act.append(stop_btn)

            edit_btn = Gtk.Button(icon_name="document-edit-symbolic")
            edit_btn.set_tooltip_text("Đổi tên, ảnh đại diện, màu")
            edit_btn.connect("clicked", self.on_edit_clicked, prof)
            act.append(edit_btn)

            del_btn = Gtk.Button(icon_name="user-trash-symbolic")
            del_btn.add_css_class("destructive-action")
            del_btn.set_tooltip_text("Xóa tài khoản này")
            del_btn.connect("clicked", self.on_delete_clicked, prof)
            act.append(del_btn)

            card.append(act)
            self.flow.append(card)

    def on_launch_clicked(self, _btn, prof):
        sync_profile_desktop(prof)
        launch_profile(prof)
        self.notify(f"Đang mở {prof['name']}...")
        GLib.timeout_add_seconds(2, lambda: (self.rebuild_grid(), False)[1])

    def on_kill_clicked(self, _btn, prof):
        kill_profile(prof)
        self.notify(f"Đã tắt {prof['name']}")
        GLib.timeout_add_seconds(1, lambda: (self.rebuild_grid(), False)[1])

    def on_add_clicked(self, _btn):
        next_num = str(len(self.profiles) + 1)
        color = PALETTE[len(self.profiles) % len(PALETTE)][1]
        self.open_profile_dialog(
            existing=None,
            defaults={
                "id": next_num,
                "name": f"Zalo {next_num}",
                "badge": next_num,
                "color": color,
                "avatar": "",
                "use_default_data": False,
                "standalone_app": True,
                "ozone": "wayland",
                "appimage": default_appimage(),
            },
        )

    def on_edit_clicked(self, _btn, prof):
        self.open_profile_dialog(existing=prof, defaults=dict(prof))

    def open_profile_dialog(self, existing, defaults):
        dlg = Adw.Dialog(title="Chỉnh sửa hồ sơ Zalo" if existing else "Tạo tài khoản Zalo mới")
        dlg.set_content_width(460)
        dlg.set_content_height(500)

        tv = Adw.ToolbarView()
        dlg.set_child(tv)
        tv.add_top_bar(Adw.HeaderBar())

        scroll = Gtk.ScrolledWindow()
        scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        tv.set_content(scroll)

        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        box.set_margin_top(14)
        box.set_margin_bottom(14)
        box.set_margin_start(16)
        box.set_margin_end(16)
        scroll.set_child(box)

        selected_avatar = {"path": defaults.get("avatar", "")}

        grp = Adw.PreferencesGroup()
        box.append(grp)

        name_row = Adw.EntryRow(title="Tên tài khoản (VD: Thanh Tân - Công việc)")
        name_row.set_text(defaults.get("name", ""))
        grp.add(name_row)

        badge_row = Adw.EntryRow(title="Ký hiệu dự phòng khi chưa chọn ảnh (1-2 ký tự)")
        badge_row.set_text(defaults.get("badge", ""))
        grp.add(badge_row)

        avatar_row = Adw.ActionRow(
            title="Ảnh đại diện làm logo",
            subtitle=Path(selected_avatar["path"]).name if selected_avatar["path"] else "Chưa chọn (đang dùng logo Zalo + số)",
        )
        av_btns = Gtk.Box(spacing=6, valign=Gtk.Align.CENTER)
        pick_btn = Gtk.Button(label="Chọn ảnh")
        clear_btn = Gtk.Button(icon_name="edit-clear-symbolic")
        clear_btn.set_tooltip_text("Bỏ ảnh, quay về logo Zalo")
        av_btns.append(pick_btn)
        av_btns.append(clear_btn)
        avatar_row.add_suffix(av_btns)
        grp.add(avatar_row)

        def on_pick_avatar(_b):
            fd = Gtk.FileDialog(title="Chọn ảnh đại diện cho tài khoản Zalo")
            flt = Gtk.FileFilter()
            flt.set_name("Ảnh (PNG, JPG, WebP, SVG)")
            for pat in ("*.png", "*.jpg", "*.jpeg", "*.webp", "*.svg"):
                flt.add_pattern(pat)
            flts = Gio.ListStore.new(Gtk.FileFilter)
            flts.append(flt)
            fd.set_filters(flts)

            def on_done(dialog, result):
                try:
                    f = dialog.open_finish(result)
                    if f and f.get_path():
                        selected_avatar["path"] = f.get_path()
                        avatar_row.set_subtitle(Path(f.get_path()).name)
                except Exception:
                    pass

            fd.open(self, None, on_done)

        def on_clear_avatar(_b):
            selected_avatar["path"] = ""
            avatar_row.set_subtitle("Chưa chọn (đang dùng logo Zalo + số)")

        pick_btn.connect("clicked", on_pick_avatar)
        clear_btn.connect("clicked", on_clear_avatar)

        color_names = Gtk.StringList.new([f"{n} ({c})" for n, c in PALETTE])
        color_row = Adw.ComboRow(title="Màu viền / huy hiệu", model=color_names)
        cur_color = defaults.get("color", PALETTE[0][1])
        cur_idx = next((i for i, (_, c) in enumerate(PALETTE) if c.lower() == cur_color.lower()), 0)
        color_row.set_selected(cur_idx)
        grp.add(color_row)

        imgs = find_appimages() or [default_appimage()]
        img_names = Gtk.StringList.new([Path(p).name for p in imgs])
        img_row = Adw.ComboRow(title="Bản AppImage", model=img_names)
        cur_img = defaults.get("appimage", imgs[0])
        img_idx = imgs.index(cur_img) if cur_img in imgs else 0
        img_row.set_selected(img_idx)
        grp.add(img_row)

        standalone_row = Adw.SwitchRow(
            title="Tạo app riêng trên Menu / Dock",
            subtitle="Xuất file .desktop & icon riêng để ghim độc lập",
        )
        standalone_row.set_active(defaults.get("standalone_app", True))
        grp.add(standalone_row)

        actions = Gtk.Box(spacing=8, halign=Gtk.Align.END)
        actions.set_margin_top(8)
        cancel_btn = Gtk.Button(label="Hủy")
        cancel_btn.connect("clicked", lambda *_: dlg.close())
        save_btn = Gtk.Button(label="Lưu" if existing else "Tạo & đồng bộ")
        save_btn.add_css_class("suggested-action")
        actions.append(cancel_btn)
        actions.append(save_btn)
        box.append(actions)

        def on_save(_b):
            name = name_row.get_text().strip() or defaults["name"]
            badge = (badge_row.get_text().strip() or name[:1])[:2].upper()
            color = PALETTE[color_row.get_selected()][1]
            appimage = imgs[img_row.get_selected()]
            standalone = standalone_row.get_active()

            if existing is not None:
                pid = existing["id"]
                target = existing
            else:
                base_id = slugify(name.replace("Zalo", "").strip() or name)
                existing_ids = {p["id"] for p in self.profiles}
                pid = base_id
                n = 2
                while pid in existing_ids:
                    pid = f"{base_id}-{n}"
                    n += 1
                target = {
                    "id": pid,
                    "use_default_data": False,
                    "ozone": "wayland",
                }
                self.profiles.append(target)

            av_src = selected_avatar["path"]
            av_saved = ""
            if av_src and Path(av_src).is_file():
                AVATAR_DIR.mkdir(parents=True, exist_ok=True)
                ext = Path(av_src).suffix.lower() or ".png"
                dst = AVATAR_DIR / f"zalo-{pid}{ext}"
                if Path(av_src).resolve() != dst.resolve():
                    shutil.copy2(av_src, dst)
                av_saved = str(dst)

            target["name"] = name
            target["badge"] = badge
            target["color"] = color
            target["avatar"] = av_saved
            target["appimage"] = appimage
            target["standalone_app"] = standalone

            save_profiles(self.profiles)
            sync_profile_desktop(target)
            self.rebuild_grid()
            self.notify(f"Đã lưu {target['name']}")
            dlg.close()

        save_btn.connect("clicked", on_save)
        dlg.present(self)

    def on_delete_clicked(self, _btn, prof):
        pid = prof["id"]
        data_desc = "~/.config/ZaloData (hồ sơ mặc định)" if prof.get("use_default_data") else f"~/.config/zalo-{pid}"
        dlg = Adw.AlertDialog(
            heading=f"Xóa hồ sơ {prof['name']}?",
            body=f"Bạn có muốn chỉ gỡ khỏi Panel & Menu hay xóa luôn toàn bộ dữ liệu tại {data_desc}?",
        )
        dlg.add_response("cancel", "Hủy")
        dlg.add_response("keep", "Chỉ gỡ khỏi Panel & Menu")
        dlg.add_response("purge", "Xóa cả dữ liệu")
        dlg.set_response_appearance("purge", Adw.ResponseAppearance.DESTRUCTIVE)
        dlg.set_default_response("cancel")

        def on_resp(_d, resp):
            if resp == "cancel":
                return
            kill_profile(prof)
            desk_path = DESKTOP_DIR / f"zalo-{pid}.desktop"
            icon_path = ICON_DIR / f"zalo-{pid}.svg"
            if desk_path.exists():
                desk_path.unlink()
            if icon_path.exists():
                icon_path.unlink()
            av = prof.get("avatar")
            if av and Path(av).is_file() and str(AVATAR_DIR) in str(av):
                Path(av).unlink(missing_ok=True)
            if resp == "purge":
                if prof.get("use_default_data"):
                    shutil.rmtree(HOME / ".config/ZaloData", ignore_errors=True)
                else:
                    for p in (
                        HOME / ".config" / f"zalo-{pid}",
                        HOME / ".local/share" / f"zalo-{pid}",
                        HOME / ".cache" / f"zalo-{pid}",
                    ):
                        shutil.rmtree(p, ignore_errors=True)
            self.profiles = [p for p in self.profiles if p["id"] != pid]
            save_profiles(self.profiles)
            refresh_desktop_db()
            self.rebuild_grid()
            self.notify(f"Đã xóa {prof['name']}")

        dlg.connect("response", on_resp)
        dlg.present(self)


class ZaloPanelApp(Adw.Application):
    def __init__(self):
        super().__init__(application_id="net.vietnamlinuxfamily.zalo_panel", flags=Gio.ApplicationFlags.FLAGS_NONE)

    def do_activate(self):
        win = self.props.active_window
        if not win:
            win = ZaloPanelWindow(self)
        win.present()


if __name__ == "__main__":
    app = ZaloPanelApp()
    sys.exit(app.run(sys.argv))
