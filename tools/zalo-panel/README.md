# Zalo Panel (Multi-Account Manager for Linux)

Ứng dụng GTK4 + Libadwaita nhỏ gọn giúp quản lý, mở nhiều tài khoản Zalo song song và tạo app Zalo độc lập trên Menu / Dock (Wayland / COSMIC / GNOME / KDE).

## Tính năng
- **Chọn & mở nhanh từng tài khoản Zalo:** Mỗi tài khoản dùng thư mục `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME` tách biệt hoàn toàn.
- **Hiển thị trạng thái trực tiếp:** Tự phát hiện hồ sơ nào đang chạy.
- **Tạo thêm app Zalo riêng biệt:** Tự sinh icon SVG có chấm màu + ký hiệu riêng (`1`, `2`, `CV`...), tạo file `.desktop` riêng kèm `--class=zalo-<id>` và cập nhật `update-desktop-database` để ghim độc lập trên Dock.
- **Chọn bản AppImage linh hoạt:** Hỗ trợ chuyển giữa bản `Original` và `+ZaDark` cho từng hồ sơ.

## Chạy nhanh
```bash
python3 tools/zalo-panel/zalo_panel.py
```

Yêu cầu: Python 3, PyGObject (`python-gobject`), GTK4, Libadwaita (`libadwaita`).
