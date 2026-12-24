# Lịch sử phiên bản PulseBar

## v1.3.0 (2026-12-24)
Giao diện mới dễ đọc hơn, nhẹ máy hơn nhiều, và PulseBar không còn chạy bằng quyền Admin.

**Giao diện**
- Bảng chi tiết xếp theo hàng: tên linh kiện, đường tải của khoảng một phút gần nhất, rồi tới nhiệt độ. Chữ to hơn, dùng font của Windows; JetBrains Mono chỉ còn dùng cho số.
- Công suất cả máy tách thành CPU, GPU, phần còn lại và phần nguồn làm hao phí.
- Bỏ các hiệu ứng phát sáng. Tuyết rơi vẫn còn và giữ nguyên mức bạn đã chọn.
- Dùng được bằng bàn phím và trình đọc màn hình, tôn trọng cài đặt giảm chuyển động của Windows.
- Thanh taskbar chỉ vẽ lại khi số thay đổi.

**An toàn**
- Chỉ một bộ đọc cảm biến nhỏ trong `Program Files` có quyền Admin. Phần còn lại chạy với quyền thường.
- Ai đang bật tự khởi động ở bản cũ sẽ được chuyển sang cách mới trong lần chạy đầu.
- Tự khởi động hoạt động cả khi laptop dùng pin và không còn bị Windows dừng sau 72 giờ.
- Cập nhật tải thẳng từ GitHub qua HTTPS, không còn chạy script PowerShell. Bản mới không chạy được thì tự quay về bản cũ.
- Bỏ mục tự chọn nguồn cập nhật.

**Sửa lỗi**
- `energy.json` hoặc `config.json` bị hỏng không còn làm mất dữ liệu: có bản sao lưu, và file hỏng được giữ lại.
- Mất mạng thì báo mất mạng, không báo "đang dùng bản mới nhất". Bản cũ hơn không còn bị mời cập nhật.
- Xoá lịch sử điện cần bấm hai lần và để lại một bản sao.

## v1.2.1 đến v1.2.5
Sửa lỗi thanh bị taskbar che và nhấp nháy, sửa bước mở lại sau khi cập nhật, nhúng font JetBrains Mono.

## v1.2.0 (2026-12-20)
- **Hỗ trợ đầy đủ CPU & GPU AMD (chạy đa máy):**
  - Nhúng sẵn module PawnIO `AMDFamily17.bin` (Ryzen Zen 1–5): tự nhận diện CPU Intel hoặc AMD để đọc nhiệt độ Tctl/Tdie (SMN `0x59800`) và công suất gói RAPL (`0xC0010299`/`0xC001029B`).
  - Hỗ trợ card đồ họa **AMD Radeon** qua `atiadlxx.dll` (PMLog cho RX 5000/6000/7000/8000 & APU + fallback OverdriveN cho RX 400/500/Vega).
- **Cập nhật Online qua GitHub Releases (có kiểm tra SHA-256):**
  - Hỗ trợ cả nguồn cục bộ lẫn link HTTPS (`https://github.com/<user>/<repo>/releases/latest/download`), chỉnh trực tiếp trong Cài đặt.
  - Kèm GitHub Actions workflow `.github/workflows/release.yml` tự build & phát hành khi đẩy tag `v*`.
  - Cập nhật chỉ ghi đè `PulseBar.exe`, **tuyệt đối không reset `energy.json` hay `config.json`** của từng máy.

## v1.1.0 (2026-12-20)
- **Nút Cập nhật 1 chạm (`↻`) ngay cạnh nút Cài đặt (`⚙`)**: Tự phát hiện bản build mới (so sánh SHA-256), tự lưu `energy.json`, ghi đè chính `PulseBar.exe` đang chạy và khởi động lại ngay (giữ nguyên quyền Admin, không mất cấu hình).
- **Nhúng sẵn `IntelMSR.bin` vào trong `PulseBar.exe`**: Chép rời 1 file `.exe` đi đâu cũng tự đọc được nhiệt độ & công suất CPU Intel (PawnIO).
- **Đo điện năng PC & tính tiền điện nhà dân EVN (QĐ 2892/QĐ-BCT, 5 bậc + 8% VAT)**:
  - Đọc trực tiếp CPU/DRAM RAPL + GPU NVML + đường cong hiệu suất nguồn 80+ Bronze 230V EU (`VSP VGP750BRU 750W`).
  - Lưu lịch sử offline hàng ngày / hàng tháng / hàng năm tại `energy.json` với màn `Lịch sử ›` lọc từng ngày theo tháng.
- **Sửa triệt để lỗi UI tràn/cắt lề** và căn vừa khít không có thanh cuộn thừa ở màn chính.

## v1.0.0 (2026-12-20)
- Phiên bản Portable Offline đầu tiên cho Windows 11 (Mẫu 2 vòng cung đồng hồ, màu nhiệt liên tục lạnh → nóng, nền tuyết rơi đa lớp theo FPS màn hình, 100% Tiếng Việt).
