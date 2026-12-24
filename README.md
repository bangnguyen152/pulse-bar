# PulseBar

Nhiệt độ, mức tải và tiền điện của máy tính, nằm ngay trên thanh taskbar Windows 11.

![Thanh PulseBar trên taskbar, nền tối và nền sáng](docs/images/pulsebar-bar.png)

**[Tải PulseBar-portable.zip](https://github.com/bangnguyen152/pulse-bar/releases/latest/download/PulseBar-portable.zip)**, giải nén rồi chạy `PulseBar.exe`. Không cần cài đặt. [Có gì mới](CHANGELOG.md)

![Bảng chi tiết ở nền tối và nền sáng](docs/images/pulsebar-hero.png)

*Số liệu trong ảnh là ví dụ.*

## Xem được gì

| | |
| :-- | :-- |
| **CPU** | Mức tải, nhiệt độ, nhân nóng nhất, công suất. Intel và AMD Ryzen |
| **GPU** | Mức tải, nhiệt độ, VRAM, quạt, công suất. NVIDIA và AMD Radeon |
| **RAM** | Đang dùng và còn trống |
| **Tiền điện** | Hôm nay, tháng này, năm nay, theo giá điện sinh hoạt EVN đã gồm 8% VAT hoặc giá bạn tự nhập |

Tiền điện là số ước tính: công suất CPU và GPU đo trực tiếp, phần còn lại của máy và hao phí của nguồn được tính theo mức trung bình. Màn hình không được tính.

![Lịch sử điện, cài đặt và cảnh báo nóng](docs/images/pulsebar-views.png)

## Bật nhiệt độ CPU

Windows chỉ cho chương trình có quyền Admin đọc cảm biến CPU. Bạn cần làm một lần:

1. Cài driver có chữ ký số [PawnIO](https://pawnio.eu).
2. Bấm vào PulseBar, chọn **Bật** ở dòng "Chưa đọc được nhiệt độ CPU", rồi chọn Yes.

Bước này đặt một bộ đọc nhỏ vào `C:\Program Files\PulseBar`, nơi chương trình thường không sửa được. Chỉ bộ đọc đó có quyền cao. PulseBar chạy với quyền thường và chỉ đọc được số từ nó. Khi PulseBar tắt, bộ đọc ngủ.

## Dữ liệu và mạng

| File | Nội dung |
| :-- | :-- |
| `config.json` | Cài đặt |
| `energy.json` | Lịch sử điện theo ngày, tháng, năm |
| `energy.backup.json` | Bản sao lưu, tự dùng khi file chính bị hỏng |

Các file nằm cạnh `PulseBar.exe`, hoặc trong `%AppData%\PulseBar` nếu thư mục đó không ghi được. Cập nhật không đụng tới chúng.

PulseBar chỉ dùng mạng để hỏi github.com xem có bản mới, vài giờ một lần. Tắt được trong Cài đặt.

## Cập nhật

Bấm nút mũi tên tròn trong bảng chi tiết. PulseBar tải bản mới từ đúng repo này, kiểm tra SHA-256, thay file rồi mở lại. Nếu bản mới không chạy được, bản cũ tự quay về.

Chương trình chưa có chữ ký số nên lần đầu mở, Windows có thể hiện *Windows protected your PC*. Chọn **More info**, rồi **Run anyway**.

## Gỡ bỏ

Trong Cài đặt, tắt **Đọc nhiệt độ CPU** và **Mở cùng Windows**, bấm **Thoát**, rồi xoá thư mục.

## Tự build

Cần Node.js 22 trở lên, Rust stable và Visual Studio Build Tools (C++).

```powershell
npm ci
npm run build
cargo build --release --locked --manifest-path src-tauri/Cargo.toml
```

Test: `npm test` và `cargo test --lib --locked --manifest-path src-tauri/Cargo.toml`.

Phát hành: tăng số phiên bản trong `package.json`, `src-tauri/Cargo.toml` và `src-tauri/tauri.conf.json`, thêm mục vào `CHANGELOG.md`, rồi đẩy tag `vX.Y.Z`. GitHub Actions chạy toàn bộ test trước khi phát hành.

Giấy phép của các thành phần đi kèm: [THIRD-PARTY.md](THIRD-PARTY.md).
