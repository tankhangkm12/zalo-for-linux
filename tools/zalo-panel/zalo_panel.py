#!/usr/bin/env python3
import glob
import json
import os
import re
import shutil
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
    files = sorted(
        [str(p) for p in APPS_DIR.glob("Zalo-*.AppImage") if p.is_file()],
        key=lambda p: (0 if "ZaDark" in p else 1, p),
    )
    return files


def default_appimage():
    imgs = find_appimages()
    return imgs[0] if imgs else str(APPS_DIR / "Zalo-26.12.10+ZaDark-26.3-e4dba2b-x86_64.AppImage")


def slugify(text):
    s = re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")
    return s or "profile"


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


def refresh_desktop_db():
    if shutil.which("update-desktop-database"):
        subprocess.run(["update-desktop-database", str(DESKTOP_DIR)], check=False)


def sync_profile_desktop(profile):
    DESKTOP_DIR.mkdir(parents=True, exist_ok=True)
    pid = profile["id"]
    wm_class = f"zalo-{pid}"
    icon_path = ICON_DIR / f"zalo-{pid}.svg"
    icon_str = make_badged_svg(profile.get("badge", pid[:2]), profile.get("color", "#3B82F6"), icon_path)
    desk_path = DESKTOP_DIR / f"zalo-{pid}.desktop"

    if not profile.get("standalone_app", True):
        if desk_path.exists():
            desk_path.unlink()
            refresh_desktop_db()
        return str(icon_str), None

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
    return str(icon_str), str(desk_path)


def is_profile_running(profile):
    wm_class = f"zalo-{profile['id']}"
    use_default = profile.get("use_default_data", False)
    for proc in glob.glob("/proc/[0-9]*"):
        try:
            raw = Path(proc, "cmdline").read_bytes()
            if b"zalo" not in raw.lower():
                continue
            cmd = raw.replace(b"\x00", b" ").decode("utf-8", "ignore")
            if "--type=" in cmd:
                continue
            if f"--class={wm_class}" in cmd:
                return True
            if use_default and "--class=" not in cmd and "/zalo" in cmd:
                return True
        except OSError:
            continue
    return False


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
            if isinstance(data, list) and data:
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
        self.set_default_size(560, 520)
        self.profiles = load_profiles()

        css = Gtk.CssProvider()
        css.load_from_data(b"""
            .badge-pill {
                border-radius: 999px;
                color: #ffffff;
                font-weight: 800;
                min-width: 36px;
                min-height: 36px;
                font-size: 15px;
            }
            .status-running {
                color: #10B981;
                font-weight: 600;
            }
            .status-stopped {
                opacity: 0.65;
            }
        """)
        Gtk.StyleContext.add_provider_for_display(
            Gdk.Display.get_default(), css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
        )

        toolbar_view = Adw.ToolbarView()
        self.set_content(toolbar_view)

        header = Adw.HeaderBar()
        header.set_title_widget(Adw.WindowTitle(title="Zalo Panel", subtitle="Quản lý & mở nhiều tài khoản Zalo"))

        add_btn = Gtk.Button(label="+ Thêm Zalo")
        add_btn.add_css_class("suggested-action")
        add_btn.connect("clicked", self.on_add_clicked)
        header.pack_end(add_btn)

        refresh_btn = Gtk.Button(icon_name="view-refresh-symbolic")
        refresh_btn.set_tooltip_text("Cập nhật trạng thái")
        refresh_btn.connect("clicked", lambda *_: self.rebuild_list())
        header.pack_start(refresh_btn)

        toolbar_view.add_top_bar(header)

        self.toast_overlay = Adw.ToastOverlay()
        toolbar_view.set_content(self.toast_overlay)

        scroll = Gtk.ScrolledWindow()
        scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.toast_overlay.set_child(scroll)

        clamp = Adw.Clamp()
        clamp.set_maximum_size(640)
        clamp.set_margin_top(16)
        clamp.set_margin_bottom(16)
        clamp.set_margin_start(16)
        clamp.set_margin_end(16)
        scroll.set_child(clamp)

        self.main_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14)
        clamp.set_child(self.main_box)

        self.group = Adw.PreferencesGroup(
            title="Tài khoản Zalo",
            description="Bấm Mở để chạy tài khoản tương ứng. Mỗi hồ sơ tách dữ liệu độc lập và có thể tạo app riêng trên Menu/Dock.",
        )
        self.main_box.append(self.group)
        self.rows = []

        self.rebuild_list()
        GLib.timeout_add_seconds(4, self._periodic_refresh)

    def _periodic_refresh(self):
        self.rebuild_list()
        return True

    def notify(self, msg):
        self.toast_overlay.add_toast(Adw.Toast(title=msg, timeout=3))

    def rebuild_list(self):
        for r in self.rows:
            self.group.remove(r)
        self.rows.clear()

        for prof in self.profiles:
            running = is_profile_running(prof)
            sub_parts = [
                "Đang chạy" if running else "Chưa mở",
                "Hồ sơ mặc định (~/.config/ZaloData)" if prof.get("use_default_data") else f"~/.config/zalo-{prof['id']}",
            ]
            if prof.get("standalone_app", True):
                sub_parts.append("Có app riêng trên Menu")

            row = Adw.ActionRow(
                title=prof.get("name", f"Zalo {prof['id']}"),
                subtitle=" • ".join(sub_parts),
            )

            badge_lbl = Gtk.Label(label=(prof.get("badge", prof["id"])[:2]).upper())
            badge_lbl.add_css_class("badge-pill")
            color = prof.get("color", "#3B82F6")
            bcss = Gtk.CssProvider()
            bcss.load_from_data(f".badge-bg {{ background-color: {color}; }}".encode())
            badge_lbl.get_style_context().add_provider(bcss, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
            badge_lbl.add_css_class("badge-bg")
            badge_lbl.set_valign(Gtk.Align.CENTER)
            row.add_prefix(badge_lbl)

            btn_box = Gtk.Box(spacing=6)
            btn_box.set_valign(Gtk.Align.CENTER)

            open_btn = Gtk.Button(label="Mở lại" if running else "Mở")
            if not running:
                open_btn.add_css_class("suggested-action")
            open_btn.connect("clicked", self.on_launch_clicked, prof)
            btn_box.append(open_btn)

            edit_btn = Gtk.Button(icon_name="document-edit-symbolic")
            edit_btn.set_tooltip_text("Chỉnh sửa / Tạo app riêng")
            edit_btn.connect("clicked", self.on_edit_clicked, prof)
            btn_box.append(edit_btn)

            if not prof.get("use_default_data", False):
                del_btn = Gtk.Button(icon_name="user-trash-symbolic")
                del_btn.add_css_class("destructive-action")
                del_btn.set_tooltip_text("Xóa hồ sơ")
                del_btn.connect("clicked", self.on_delete_clicked, prof)
                btn_box.append(del_btn)

            row.add_suffix(btn_box)
            self.group.add(row)
            self.rows.append(row)

    def on_launch_clicked(self, _btn, prof):
        sync_profile_desktop(prof)
        launch_profile(prof)
        self.notify(f"Đang mở {prof['name']}...")
        GLib.timeout_add_seconds(2, lambda: (self.rebuild_list(), False)[1])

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
                "use_default_data": False,
                "standalone_app": True,
                "ozone": "wayland",
                "appimage": default_appimage(),
            },
        )

    def on_edit_clicked(self, _btn, prof):
        self.open_profile_dialog(existing=prof, defaults=dict(prof))

    def open_profile_dialog(self, existing, defaults):
        win = Adw.Window(transient_for=self, modal=True)
        win.set_title("Chỉnh sửa hồ sơ Zalo" if existing else "Tạo tài khoản Zalo mới")
        win.set_default_size(430, 440)

        tv = Adw.ToolbarView()
        win.set_content(tv)
        hb = Adw.HeaderBar()
        tv.add_top_bar(hb)

        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        box.set_margin_top(16)
        box.set_margin_bottom(16)
        box.set_margin_start(16)
        box.set_margin_end(16)
        tv.set_content(box)

        grp = Adw.PreferencesGroup()
        box.append(grp)

        name_row = Adw.EntryRow(title="Tên hiển thị (VD: Zalo Công việc)")
        name_row.set_text(defaults.get("name", ""))
        grp.add(name_row)

        badge_row = Adw.EntryRow(title="Ký hiệu trên icon (1-2 ký tự, VD: 3, CV)")
        badge_row.set_text(defaults.get("badge", ""))
        grp.add(badge_row)

        color_names = Gtk.StringList.new([f"{n} ({c})" for n, c in PALETTE])
        color_row = Adw.ComboRow(title="Màu huy hiệu", model=color_names)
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
            subtitle="Sinh file .desktop & icon riêng để ghim độc lập",
        )
        standalone_row.set_active(defaults.get("standalone_app", True))
        grp.add(standalone_row)

        actions = Gtk.Box(spacing=8, halign=Gtk.Align.END)
        actions.set_margin_top(8)
        cancel_btn = Gtk.Button(label="Hủy")
        cancel_btn.connect("clicked", lambda *_: win.close())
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
                existing["name"] = name
                existing["badge"] = badge
                existing["color"] = color
                existing["appimage"] = appimage
                existing["standalone_app"] = standalone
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
                    "name": name,
                    "badge": badge,
                    "color": color,
                    "use_default_data": False,
                    "standalone_app": standalone,
                    "ozone": "wayland",
                    "appimage": appimage,
                }
                self.profiles.append(target)

            save_profiles(self.profiles)
            sync_profile_desktop(target)
            self.rebuild_list()
            self.notify(f"Đã lưu {target['name']}")
            win.close()

        save_btn.connect("clicked", on_save)
        win.present()

    def on_delete_clicked(self, _btn, prof):
        dlg = Adw.MessageDialog(
            transient_for=self,
            heading=f"Xóa hồ sơ {prof['name']}?",
            body=f"Thao tác này sẽ xóa shortcut và mục khỏi Zalo Panel. Bạn có muốn xóa luôn dữ liệu tại ~/.config/zalo-{prof['id']} không?",
        )
        dlg.add_response("cancel", "Hủy")
        dlg.add_response("keep", "Chỉ xóa khỏi Panel & Menu")
        dlg.add_response("purge", "Xóa cả dữ liệu")
        dlg.set_response_appearance("purge", Adw.ResponseAppearance.DESTRUCTIVE)
        dlg.set_default_response("cancel")

        def on_resp(_d, resp):
            if resp == "cancel":
                return
            pid = prof["id"]
            desk_path = DESKTOP_DIR / f"zalo-{pid}.desktop"
            icon_path = ICON_DIR / f"zalo-{pid}.svg"
            if desk_path.exists():
                desk_path.unlink()
            if icon_path.exists():
                icon_path.unlink()
            if resp == "purge":
                for p in (
                    HOME / ".config" / f"zalo-{pid}",
                    HOME / ".local/share" / f"zalo-{pid}",
                    HOME / ".cache" / f"zalo-{pid}",
                ):
                    shutil.rmtree(p, ignore_errors=True)
            self.profiles = [p for p in self.profiles if p["id"] != pid]
            save_profiles(self.profiles)
            refresh_desktop_db()
            self.rebuild_list()
            self.notify(f"Đã xóa {prof['name']}")

        dlg.connect("response", on_resp)
        dlg.present()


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
