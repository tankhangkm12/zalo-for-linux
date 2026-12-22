use crate::config::{
    available_appimages, default_appimage, load_profiles, next_profile_id, profile_xdg_cache,
    profile_xdg_config, profile_xdg_data, save_profiles, Profile, COLOR_CHOICES,
};
use crate::icon::{
    build_profile_icon, ensure_zalo_base_desktop, import_avatar, profile_icon_path,
    remove_profile_desktop, write_profile_desktop,
};
use crate::process::{launch_profile, scan_all_profiles, stop_profile_pids};
use adw::gio;
use adw::glib;

use adw::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const CSS: &str = r#"
.zalo-card {
    background-color: alpha(@card_bg_color, 0.92);
    border-radius: 16px;
    padding: 14px 12px 12px 12px;
    border: 1px solid alpha(@borders, 0.45);
}
.zalo-card:hover {
    border-color: alpha(@accent_bg_color, 0.75);
}
.icon-launch-btn {
    background: transparent;
    border: none;
    padding: 4px;
    border-radius: 999px;
}
.icon-launch-btn:hover {
    background-color: alpha(@accent_bg_color, 0.14);
}
.card-title {
    font-weight: 700;
    font-size: 14px;
}
.status-on {
    color: #10B981;
    font-size: 12px;
    font-weight: 600;
}
.status-off {
    color: alpha(@window_fg_color, 0.55);
    font-size: 12px;
}
"#;

#[derive(Clone)]
struct CardHandles {
    status_label: gtk::Label,
    open_btn: gtk::Button,
    stop_btn: gtk::Button,
    running: Rc<RefCell<bool>>,
}

struct AppState {
    window: adw::ApplicationWindow,
    flow: gtk::FlowBox,
    profiles: RefCell<Vec<Profile>>,
    cards: RefCell<HashMap<String, CardHandles>>,
    shared_profiles: Arc<Mutex<Vec<Profile>>>,
    status_cache: RefCell<HashMap<String, bool>>,
}

pub fn build_ui(app: &adw::Application) {
    ensure_zalo_base_desktop();

    let provider = gtk::CssProvider::new();
    provider.load_from_string(CSS);
    if let Some(display) = adw::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    let initial_profiles = load_profiles();
    // Auto-shrink any bloated legacy SVG (>150 KB) on startup
    for p in &initial_profiles {
        let icon_p = profile_icon_path(&p.id);
        let bloated = fs::metadata(&icon_p)
            .map(|m| m.len() > 200_000)
            .unwrap_or(true)
            || fs::read_to_string(&icon_p)
                .map(|s| s.contains("data:image/jpeg"))
                .unwrap_or(true);
        if bloated {
            let _ = build_profile_icon(p);
        }
    }

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Zalo Panel")
        .default_width(560)
        .default_height(400)
        .build();

    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    let title = adw::WindowTitle::new("Zalo Panel", "Bấm vào icon để mở tài khoản Zalo");
    header.set_title_widget(Some(&title));

    let refresh_btn = gtk::Button::from_icon_name("view-refresh-symbolic");
    refresh_btn.set_tooltip_text(Some("Làm mới trạng thái"));
    header.pack_start(&refresh_btn);

    let add_btn = gtk::Button::with_label("+ Thêm Zalo");
    add_btn.add_css_class("suggested-action");
    header.pack_end(&add_btn);

    toolbar.add_top_bar(&header);

    let scroll = gtk::ScrolledWindow::builder()
        .hexpand(true)
        .vexpand(true)
        .build();

    let flow = gtk::FlowBox::builder()
        .valign(gtk::Align::Start)
        .halign(gtk::Align::Fill)
        .max_children_per_line(4)
        .min_children_per_line(2)
        .selection_mode(gtk::SelectionMode::None)
        .column_spacing(14)
        .row_spacing(14)
        .margin_top(18)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .homogeneous(true)
        .build();

    scroll.set_child(Some(&flow));
    toolbar.set_content(Some(&scroll));
    window.set_content(Some(&toolbar));

    let shared_profiles = Arc::new(Mutex::new(initial_profiles.clone()));
    let state = Rc::new(AppState {
        window: window.clone(),
        flow,
        profiles: RefCell::new(initial_profiles),
        cards: RefCell::new(HashMap::new()),
        shared_profiles: shared_profiles.clone(),
        status_cache: RefCell::new(HashMap::new()),
    });

    // Initial full grid build (done ONCE, never repeated on timer!)
    rebuild_grid(&state);
    trigger_status_scan(state.clone());

    // Refresh button triggers immediate background scan
    {
        let st = state.clone();
        refresh_btn.connect_clicked(move |_| {
            trigger_status_scan(st.clone());
        });
    }

    // Add button opens Adw::Dialog
    {
        let st = state.clone();
        add_btn.connect_clicked(move |_| {
            open_profile_dialog(st.clone(), None);
        });
    }

    // Background monitor thread: scans /proc ONCE every 3 seconds and wakes UI ONLY on changes!
    {
        let shared = shared_profiles.clone();
        let state_weak = Rc::downgrade(&state);
        // Channel from background thread -> main thread
        let (tx, rx) = std::sync::mpsc::channel::<HashMap<String, bool>>();
        let tx_bg = tx;
        thread::spawn(move || {
            let mut last: HashMap<String, bool> = HashMap::new();
            loop {
                thread::sleep(Duration::from_secs(3));
                let snapshot = {
                    match shared.lock() {
                        Ok(g) => g.clone(),
                        Err(_) => continue,
                    }
                };
                let pids_map = scan_all_profiles(&snapshot);
                let next: HashMap<String, bool> = pids_map
                    .into_iter()
                    .map(|(k, v)| (k, !v.is_empty()))
                    .collect();
                if next != last {
                    last = next.clone();
                    if tx_bg.send(next).is_err() {
                        break;
                    }
                }
            }
        });

        // Lightweight main-loop receiver (10ns try_recv, zero widget churn)
        glib::timeout_add_local(Duration::from_millis(500), move || {
            let Some(st) = state_weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let mut latest = None;
            while let Ok(map) = rx.try_recv() {
                latest = Some(map);
            }
            if let Some(map) = latest {
                apply_status_diff(&st, &map);
            }
            glib::ControlFlow::Continue
        });
    }

    window.present();
}

fn trigger_status_scan(state: Rc<AppState>) {
    let snapshot = state.profiles.borrow().clone();
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let map: HashMap<String, bool> = scan_all_profiles(&snapshot)
            .into_iter()
            .map(|(k, v)| (k, !v.is_empty()))
            .collect();
        let _ = tx.send(map);
    });
    glib::timeout_add_local(Duration::from_millis(40), move || {
        if let Ok(map) = rx.try_recv() {
            apply_status_diff(&state, &map);
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}

fn apply_status_diff(state: &Rc<AppState>, status_map: &HashMap<String, bool>) {
    *state.status_cache.borrow_mut() = status_map.clone();
    let cards = state.cards.borrow();
    for (id, handles) in cards.iter() {
        let is_running = *status_map.get(id).unwrap_or(&false);
        let mut prev = handles.running.borrow_mut();
        if *prev == is_running {
            continue;
        }
        *prev = is_running;
        if is_running {
            handles.status_label.set_label("● Đang chạy");
            handles.status_label.remove_css_class("status-off");
            handles.status_label.add_css_class("status-on");
            handles.open_btn.remove_css_class("suggested-action");
            handles.stop_btn.set_visible(true);
        } else {
            handles.status_label.set_label("○ Chưa mở");
            handles.status_label.remove_css_class("status-on");
            handles.status_label.add_css_class("status-off");
            handles.open_btn.add_css_class("suggested-action");
            handles.stop_btn.set_visible(false);
        }
    }
}

fn rebuild_grid(state: &Rc<AppState>) {
    while let Some(child) = state.flow.first_child() {
        state.flow.remove(&child);
    }
    state.cards.borrow_mut().clear();

    let profiles = state.profiles.borrow().clone();
    if profiles.is_empty() {
        let empty = adw::StatusPage::builder()
            .title("Chưa có tài khoản Zalo nào")
            .description("Bấm '+ Thêm Zalo' ở góc trên bên phải để tạo hồ sơ mới.")
            .icon_name("system-users-symbolic")
            .build();
        state.flow.insert(&empty, -1);
        return;
    }

    let status_cache = state.status_cache.borrow().clone();

    for prof in profiles {
        let running = *status_cache.get(&prof.id).unwrap_or(&false);
        let icon_p = profile_icon_path(&prof.id);
        if !icon_p.is_file() {
            let _ = build_profile_icon(&prof);
        }

        let card = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .width_request(160)
            .height_request(200)
            .build();
        card.add_css_class("zalo-card");

        let icon_btn = gtk::Button::new();
        icon_btn.add_css_class("icon-launch-btn");
        icon_btn.set_halign(gtk::Align::Center);
        icon_btn.set_tooltip_text(Some(&format!("Bấm để mở {}", prof.name)));
        let img = gtk::Image::from_file(&icon_p);
        img.set_pixel_size(84);
        icon_btn.set_child(Some(&img));
        {
            let p = prof.clone();
            let st = state.clone();
            icon_btn.connect_clicked(move |_| {
                launch_profile(&p);
                let st2 = st.clone();
                glib::timeout_add_local_once(Duration::from_millis(900), move || {
                    trigger_status_scan(st2);
                });
            });
        }
        card.append(&icon_btn);

        let name_lbl = gtk::Label::new(Some(&prof.name));
        name_lbl.add_css_class("card-title");
        name_lbl.set_ellipsize(adw::gtk::pango::EllipsizeMode::End);
        name_lbl.set_max_width_chars(16);
        card.append(&name_lbl);

        let st_lbl = gtk::Label::new(Some(if running {
            "● Đang chạy"
        } else {
            "○ Chưa mở"
        }));
        st_lbl.add_css_class(if running { "status-on" } else { "status-off" });
        card.append(&st_lbl);

        let act = gtk::Box::builder()
            .spacing(6)
            .halign(gtk::Align::Center)
            .margin_top(4)
            .build();

        let open_btn = gtk::Button::with_label("Mở");
        if !running {
            open_btn.add_css_class("suggested-action");
        }
        {
            let p = prof.clone();
            let st = state.clone();
            open_btn.connect_clicked(move |_| {
                launch_profile(&p);
                let st2 = st.clone();
                glib::timeout_add_local_once(Duration::from_millis(900), move || {
                    trigger_status_scan(st2);
                });
            });
        }
        act.append(&open_btn);

        let stop_btn = gtk::Button::from_icon_name("process-stop-symbolic");
        stop_btn.set_tooltip_text(Some("Tắt hẳn tiến trình Zalo này"));
        stop_btn.set_visible(running);
        {
            let p = prof.clone();
            let st = state.clone();
            stop_btn.connect_clicked(move |_| {
                let p_bg = p.clone();
                let st2 = st.clone();
                thread::spawn(move || {
                    let map = scan_all_profiles(&[p_bg.clone()]);
                    if let Some(pids) = map.get(&p_bg.id) {
                        stop_profile_pids(pids.clone());
                    }
                });
                glib::timeout_add_local_once(Duration::from_millis(1000), move || {
                    trigger_status_scan(st2);
                });
            });
        }
        act.append(&stop_btn);

        let edit_btn = gtk::Button::from_icon_name("document-edit-symbolic");
        edit_btn.set_tooltip_text(Some("Chỉnh sửa hồ sơ"));
        {
            let p = prof.clone();
            let st = state.clone();
            edit_btn.connect_clicked(move |_| {
                open_profile_dialog(st.clone(), Some(p.clone()));
            });
        }
        act.append(&edit_btn);

        let del_btn = gtk::Button::from_icon_name("user-trash-symbolic");
        del_btn.add_css_class("destructive-action");
        del_btn.set_tooltip_text(Some("Xóa tài khoản này"));
        {
            let p = prof.clone();
            let st = state.clone();
            del_btn.connect_clicked(move |_| {
                confirm_delete_profile(st.clone(), p.clone());
            });
        }
        act.append(&del_btn);

        card.append(&act);
        state.flow.insert(&card, -1);

        state.cards.borrow_mut().insert(
            prof.id.clone(),
            CardHandles {
                status_label: st_lbl,
                open_btn,
                stop_btn,
                running: Rc::new(RefCell::new(running)),
            },
        );
    }
}

fn persist_and_refresh(state: &Rc<AppState>, new_profiles: Vec<Profile>) {
    let _ = save_profiles(&new_profiles);
    if let Ok(mut g) = state.shared_profiles.lock() {
        *g = new_profiles.clone();
    }
    *state.profiles.borrow_mut() = new_profiles;
    rebuild_grid(state);
    trigger_status_scan(state.clone());
}

fn open_profile_dialog(state: Rc<AppState>, existing: Option<Profile>) {
    let is_edit = existing.is_some();
    let dialog = adw::Dialog::builder()
        .title(if is_edit {
            "Chỉnh sửa hồ sơ Zalo"
        } else {
            "Thêm tài khoản Zalo mới"
        })
        .content_width(440)
        .build();

    let toolbar = adw::ToolbarView::new();
    let hb = adw::HeaderBar::new();
    toolbar.add_top_bar(&hb);

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(12)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();

    let group = adw::PreferencesGroup::new();

    let default_id = existing
        .as_ref()
        .map(|p| p.id.clone())
        .unwrap_or_else(|| next_profile_id(&state.profiles.borrow()));

    let name_row = adw::EntryRow::builder()
        .title("Tên tài khoản (VD: Thanh Tân - Công việc)")
        .text(
            existing
                .as_ref()
                .map(|p| p.name.clone())
                .unwrap_or_else(|| format!("Zalo {default_id}")),
        )
        .build();
    group.add(&name_row);

    let badge_row = adw::EntryRow::builder()
        .title("Ký hiệu dự phòng khi chưa chọn ảnh (1-2 ký tự)")
        .text(
            existing
                .as_ref()
                .map(|p| p.badge.clone())
                .unwrap_or_else(|| default_id.clone()),
        )
        .build();
    group.add(&badge_row);

    let chosen_avatar: Rc<RefCell<String>> = Rc::new(RefCell::new(
        existing
            .as_ref()
            .map(|p| p.avatar.clone())
            .unwrap_or_default(),
    ));

    let avatar_row = adw::ActionRow::builder()
        .title("Ảnh đại diện làm logo")
        .subtitle(if chosen_avatar.borrow().is_empty() {
            "Chưa chọn (đang dùng logo Zalo + số)".to_string()
        } else {
            PathBuf::from(chosen_avatar.borrow().as_str())
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "Đã chọn ảnh".to_string())
        })
        .build();

    let pick_btn = gtk::Button::with_label("Chọn ảnh");
    pick_btn.set_valign(gtk::Align::Center);
    let clear_btn = gtk::Button::from_icon_name("edit-clear-symbolic");
    clear_btn.set_valign(gtk::Align::Center);
    clear_btn.set_tooltip_text(Some("Bỏ ảnh đại diện"));
    avatar_row.add_suffix(&pick_btn);
    avatar_row.add_suffix(&clear_btn);
    group.add(&avatar_row);

    {
        let chosen = chosen_avatar.clone();
        let row = avatar_row.clone();
        let win = state.window.clone();
        pick_btn.connect_clicked(move |_| {
            let fd = gtk::FileDialog::builder()
                .title("Chọn ảnh đại diện cho Zalo")
                .build();
            let filter = gtk::FileFilter::new();
            filter.set_name(Some("Hình ảnh"));
            filter.add_pixbuf_formats();
            let filters = gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            fd.set_filters(Some(&filters));

            let chosen2 = chosen.clone();
            let row2 = row.clone();
            fd.open(Some(&win), gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res {
                    if let Some(path) = file.path() {
                        *chosen2.borrow_mut() = path.to_string_lossy().to_string();
                        if let Some(name) = path.file_name() {
                            row2.set_subtitle(&name.to_string_lossy());
                        }
                    }
                }
            });
        });
    }
    {
        let chosen = chosen_avatar.clone();
        let row = avatar_row.clone();
        clear_btn.connect_clicked(move |_| {
            chosen.borrow_mut().clear();
            row.set_subtitle("Chưa chọn (đang dùng logo Zalo + số)");
        });
    }

    // Color dropdown
    let color_names: Vec<&str> = COLOR_CHOICES.iter().map(|(n, _)| *n).collect();
    let color_model = gtk::StringList::new(&color_names);
    let color_row = adw::ComboRow::builder()
        .title("Màu viền / huy hiệu")
        .model(&color_model)
        .build();
    let cur_color = existing
        .as_ref()
        .map(|p| p.color.as_str())
        .unwrap_or("#0068FF");
    let color_idx = COLOR_CHOICES
        .iter()
        .position(|(_, hex)| hex.eq_ignore_ascii_case(cur_color))
        .unwrap_or(0) as u32;
    color_row.set_selected(color_idx);
    group.add(&color_row);

    // AppImage version dropdown
    let imgs = available_appimages();
    let img_paths: Vec<String> = if imgs.is_empty() {
        vec![default_appimage()]
    } else {
        imgs.iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect()
    };
    let img_labels: Vec<String> = img_paths
        .iter()
        .map(|p| {
            PathBuf::from(p)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| p.clone())
        })
        .collect();
    let img_label_refs: Vec<&str> = img_labels.iter().map(|s| s.as_str()).collect();
    let app_model = gtk::StringList::new(&img_label_refs);
    let app_row = adw::ComboRow::builder()
        .title("Bản Zalo")
        .model(&app_model)
        .build();
    let cur_app = existing
        .as_ref()
        .map(|p| p.appimage.as_str())
        .unwrap_or("");
    let app_idx = img_paths
        .iter()
        .position(|p| p == cur_app)
        .unwrap_or(0) as u32;
    app_row.set_selected(app_idx);
    group.add(&app_row);

    // GPU accel toggle
    let gpu_row = adw::SwitchRow::builder()
        .title("Tăng tốc GPU phần cứng (Intel/Wayland)")
        .active(existing.as_ref().map(|p| p.gpu_accel).unwrap_or(true))
        .build();
    group.add(&gpu_row);

    // Standalone desktop app toggle
    let standalone_row = adw::SwitchRow::builder()
        .title("Tạo app riêng trên Menu / Dock")
        .active(existing.as_ref().map(|p| p.standalone_app).unwrap_or(true))
        .build();
    group.add(&standalone_row);

    content.append(&group);

    let btn_box = gtk::Box::builder()
        .spacing(8)
        .halign(gtk::Align::End)
        .margin_top(6)
        .build();
    let cancel_btn = gtk::Button::with_label("Hủy");
    let save_btn = gtk::Button::with_label(if is_edit { "Lưu" } else { "Tạo" });
    save_btn.add_css_class("suggested-action");
    btn_box.append(&cancel_btn);
    btn_box.append(&save_btn);
    content.append(&btn_box);

    toolbar.set_content(Some(&content));
    dialog.set_child(Some(&toolbar));

    {
        let dlg = dialog.clone();
        cancel_btn.connect_clicked(move |_| {
            dlg.close();
        });
    }

    {
        let dlg = dialog.clone();
        let st = state.clone();
        let existing_clone = existing.clone();
        let img_paths_clone = img_paths.clone();
        let chosen_av = chosen_avatar.clone();
        save_btn.connect_clicked(move |_| {
            let name = name_row.text().trim().to_string();
            let final_name = if name.is_empty() {
                format!("Zalo {default_id}")
            } else {
                name
            };
            let badge = badge_row.text().trim().to_string();
            let final_badge = if badge.is_empty() {
                default_id.clone()
            } else {
                badge.chars().take(2).collect()
            };
            let color = COLOR_CHOICES
                .get(color_row.selected() as usize)
                .map(|(_, hex)| (*hex).to_string())
                .unwrap_or_else(|| "#0068FF".to_string());
            let appimage = img_paths_clone
                .get(app_row.selected() as usize)
                .cloned()
                .unwrap_or_else(default_appimage);

            let raw_av = chosen_av.borrow().clone();
            let final_avatar = if raw_av.is_empty() {
                String::new()
            } else {
                let p = PathBuf::from(&raw_av);
                let expected_dest = crate::config::avatars_dir().join(format!("zalo-{default_id}.png"));
                if p == expected_dest {
                    raw_av
                } else {
                    import_avatar(&default_id, &p)
                        .map(|d| d.to_string_lossy().to_string())
                        .unwrap_or(raw_av)
                }
            };

            let updated = Profile {
                id: default_id.clone(),
                name: final_name,
                badge: final_badge,
                color,
                use_default_data: existing_clone
                    .as_ref()
                    .map(|p| p.use_default_data)
                    .unwrap_or(false),
                standalone_app: standalone_row.is_active(),
                ozone: existing_clone
                    .as_ref()
                    .map(|p| p.ozone.clone())
                    .unwrap_or_else(|| "wayland".to_string()),
                appimage,
                avatar: final_avatar,
                gpu_accel: gpu_row.is_active(),
            };

            let _ = build_profile_icon(&updated);
            let _ = write_profile_desktop(&updated);

            let mut list = st.profiles.borrow().clone();
            if let Some(pos) = list.iter().position(|p| p.id == updated.id) {
                list[pos] = updated;
            } else {
                list.push(updated);
            }
            persist_and_refresh(&st, list);
            dlg.close();
        });
    }

    dialog.present(Some(&state.window));
}

fn confirm_delete_profile(state: Rc<AppState>, profile: Profile) {
    let dlg = adw::AlertDialog::builder()
        .heading(&format!("Xóa {}?", profile.name))
        .body("Hồ sơ sẽ bị gỡ khỏi Zalo Panel và xóa app riêng trên Menu/Dock.")
        .build();

    dlg.add_response("cancel", "Hủy");
    dlg.add_response("delete", "Xóa");
    dlg.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    dlg.set_default_response(Some("cancel"));
    dlg.set_close_response("cancel");

    let wipe_check = if !profile.use_default_data {
        let cb = gtk::CheckButton::with_label("Xóa luôn dữ liệu đăng nhập riêng của tài khoản này");
        dlg.set_extra_child(Some(&cb));
        Some(cb)
    } else {
        None
    };

    let st = state.clone();
    dlg.connect_response(None, move |_, resp| {
        if resp != "delete" {
            return;
        }
        let p_bg = profile.clone();
        thread::spawn(move || {
            let map = scan_all_profiles(&[p_bg.clone()]);
            if let Some(pids) = map.get(&p_bg.id) {
                stop_profile_pids(pids.clone());
            }
        });
        remove_profile_desktop(&profile.id);
        if let Some(cb) = &wipe_check {
            if cb.is_active() {
                let _ = fs::remove_dir_all(profile_xdg_config(&profile.id));
                let _ = fs::remove_dir_all(profile_xdg_data(&profile.id));
                let _ = fs::remove_dir_all(profile_xdg_cache(&profile.id));
            }
        }
        let list: Vec<Profile> = st
            .profiles
            .borrow()
            .iter()
            .filter(|p| p.id != profile.id)
            .cloned()
            .collect();
        persist_and_refresh(&st, list);
    });

    dlg.present(Some(&state.window));
}
