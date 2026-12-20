# PulseBar — Giám Sát Phần Cứng & Tiền Điện PC Trên Taskbar Windows 11

**PulseBar** là ứng dụng **Portable** gọn nhẹ cho Windows 11, hiển thị trực tiếp mức sử dụng & nhiệt độ **CPU / RAM / GPU** ngay bên trái dấu `^` trên thanh taskbar, kèm bảng chi tiết kính mờ Acrylic với đồng hồ vòng cung, nền động tuyết rơi mượt theo FPS màn hình, và bộ đo điện năng + tính tiền điện EVN (lưu offline theo từng máy).

## Tính năng chính
- **Thanh Taskbar Windows 11 hiện đại (Mẫu Vòng Cung):** 3 vòng cung đồng hồ (`C`, `R`, `G`), màu nhiệt độ đổi mượt liên tục từ lạnh đến nóng (Xanh dương → Xanh ngọc → Xanh lá → Vàng → Cam → Đỏ), không cướp focus, tự ẩn khi mở game/video toàn màn hình.
- **Hỗ trợ đa phần cứng (Intel & AMD):**
  - **CPU Intel & AMD Ryzen (Zen 1–5):** Đọc nhiệt độ & công suất gói RAPL qua driver ký số **PawnIO** (đã nhúng sẵn cả `IntelMSR.bin` và `AMDFamily17.bin` bên trong `PulseBar.exe`).
  - **GPU NVIDIA & AMD Radeon:** Tự nhận `nvml.dll` (NVIDIA) hoặc `atiadlxx.dll` (AMD Radeon) để đọc `%`, `°C`, `VRAM`, `W`, quạt `%`.
- **Đo điện năng PC & Tính tiền điện EVN (+8% VAT):**
  - Đường cong hiệu suất nguồn 80 PLUS theo mức tải thực tế (hỗ trợ 80+ Thường / Bronze 230V / Gold / Platinum).
  - Biểu giá điện sinh hoạt EVN 5 bậc mới nhất (QĐ 2892/QĐ-BCT) + tùy chỉnh bậc điện/đơn giá.
  - Tự lưu lịch sử chi tiết **theo ngày / tháng / năm** vào file `energy.json` độc lập trên từng máy.
- **Cập nhật 1 chạm (`↻`):** Bấm nút **`↻`** ngay cạnh nút Cài đặt (`⚙`) để tự kiểm tra, tải bản mới (kiểm tra khớp SHA-256) và tự khởi động lại — **không bao giờ reset `energy.json` hay `config.json` của máy bạn**.

## Tải & Chạy nhanh
1. Tải `PulseBar-portable.zip` (hoặc `PulseBar.exe`) ở mục **Releases**.
2. Chạy trực tiếp `PulseBar.exe` (không cần cài đặt).
3. Để đọc nhiệt độ & công suất `W` chuẩn của CPU, cài driver ký số **PawnIO** 1 lần từ https://pawnio.eu rồi bấm **"Chạy quyền Admin"** trong bảng chi tiết (và bật **"Tự khởi động cùng Windows (không hỏi UAC)"** trong Cài đặt `⚙`).
