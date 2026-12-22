<div align="center">

# PulseBar — Giám Sát Phần Cứng & Tiền Điện PC Trên Taskbar Windows 11

**Nhẹ · Portable Offline · Font JetBrains Mono · Hỗ trợ Intel & AMD · Tính tiền điện EVN (+8% VAT) · Cập nhật 1 chạm (`↻`)**

[![Latest Release](https://img.shields.io/github/v/release/bangnguyen152/pulse-bar?style=flat-square&color=38bdf8&label=Phiên%20bản)](https://github.com/bangnguyen152/pulse-bar/releases/latest)
[![Platform](https://img.shields.io/badge/Windows%2011-Portable-0284c7?style=flat-square)](#tải--chạy-nhanh)
[![Hardware](https://img.shields.io/badge/Intel%20%26%20AMD-CPU%20%2F%20GPU-34d399?style=flat-square)](#tính-năng-chính)

<br/>

![Giao diện chính PulseBar trên Taskbar Windows 11](docs/images/pulsebar-hero.png)

</div>

---

## Tổng quan các màn hình

![Giao diện Sáng, Lịch sử điện năng và Cài đặt PulseBar](docs/images/pulsebar-views.png)

---

## Tính năng chính

- **Thanh Taskbar Windows 11 hiện đại (Mẫu Vòng Cung):**
  - 3 vòng cung đồng hồ (`C`, `R`, `G`) gắn ngay bên trái dấu `^`, sử dụng bộ font **JetBrains Mono** nhúng sẵn offline (đầy đủ tiếng Việt có dấu, căn cột số `tabular-nums`).
  - Màu nhiệt độ chuyển mượt liên tục từ lạnh đến nóng (*Xanh dương → Xanh ngọc → Xanh lá → Vàng → Cam → Đỏ*).
  - Chuyển động mượt theo tần số quét (FPS) màn hình, nền động tuyết rơi 3 lớp parallax, tự đổi **Sáng / Tối** theo Windows.
  - Giữ lớp hiển thị xuyên suốt bằng WinEvent Z-order guard (<1 ms), không nháy khi bấm thanh taskbar và tự ẩn gọn khi vào game/video toàn màn hình.

- **Hỗ trợ đa phần cứng (Intel & AMD):**
  - **CPU Intel & AMD Ryzen (Zen 1–5):** Đọc nhiệt độ & công suất gói RAPL qua driver ký số **PawnIO** (đã nhúng sẵn cả `IntelMSR.bin` và `AMDFamily17.bin` trực tiếp bên trong `PulseBar.exe`).
  - **GPU NVIDIA & AMD Radeon:** Tự nhận `nvml.dll` (NVIDIA) hoặc `atiadlxx.dll` (AMD Radeon) để đọc `%`, `°C`, `VRAM`, `W`, tốc độ quạt `%`.

- **Đo điện năng PC & Tính tiền điện EVN (+8% VAT):**
  - Tính công suất thực từ ổ điện dựa trên đường cong hiệu suất nguồn **80 PLUS** theo mức tải (*80+ Thường / Bronze 230V / Gold / Platinum*).
  - Biểu giá điện sinh hoạt **EVN 5 bậc** mới nhất (QĐ 2892/QĐ-BCT) + tùy chỉnh bậc điện hoặc đơn giá riêng.
  - Tự lưu lịch sử chi tiết theo **Ngày / Tháng / Năm** vào file `energy.json` độc lập trên từng máy (offline 100%).

- **Cập nhật 1 chạm (`↻`) không mất dữ liệu:**
  - Bấm nút **`↻`** ngay cạnh nút Cài đặt (`⚙`) để tự kiểm tra bản mới trên GitHub Releases, xác thực mã **SHA-256**, tự thay `PulseBar.exe` và tự khởi động lại ứng dụng.
  - File cấu hình (`config.json`) và lịch sử điện năng (`energy.json`) nằm riêng cạnh file chạy — **máy nào lưu máy đó, không bao giờ bị reset khi nâng cấp**.

---

## Tải & Chạy nhanh

1. Tải [PulseBar-portable.zip](https://github.com/bangnguyen152/pulse-bar/releases/latest/download/PulseBar-portable.zip) (hoặc file chạy trực tiếp [PulseBar.exe](https://github.com/bangnguyen152/pulse-bar/releases/latest/download/PulseBar.exe)) ở mục **[Releases](https://github.com/bangnguyen152/pulse-bar/releases/latest)**.
2. Giải nén vào thư mục bất kỳ có quyền ghi và chạy `PulseBar.exe` (không cần cài đặt).
3. Để đọc nhiệt độ & công suất `W` chuẩn của CPU (Intel & AMD), cài driver ký số **PawnIO** 1 lần từ https://pawnio.eu rồi bấm **"Chạy quyền Admin"** trong bảng chi tiết.
4. Mở **Cài đặt (`⚙`)** → bật **"Tự khởi động cùng Windows (không hỏi UAC)"** để lần sau mở máy tự chạy sẵn.

> **Lưu ý SmartScreen:** Vì là phần mềm portable tự đóng gói chưa ký chứng chỉ thương mại, lần chạy đầu tiên Windows có thể hiện cảnh báo *Windows protected your PC* — bấm **More info → Run anyway** để mở.

---

## Vị trí dữ liệu cục bộ

| File | Vị trí mặc định | Vai trò |
| :--- | :--- | :--- |
| `config.json` | Cùng thư mục với `PulseBar.exe` | Lưu cài đặt giao diện, nguồn PSU, giá điện EVN, nguồn cập nhật |
| `energy.json` | Cùng thư mục với `PulseBar.exe` | Lưu lịch sử tiêu thụ điện `Wh / kWh` theo từng ngày, tháng, năm |

*(Nếu đặt app trong thư mục chỉ đọc như `Program Files`, PulseBar sẽ tự chuyển sang lưu tại `%AppData%\PulseBar\`.)*
