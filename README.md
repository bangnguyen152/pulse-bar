<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/hero-dark.png">
    <img src="docs/images/hero-light.png" alt="PulseBar trên taskbar Windows 11, bảng chi tiết đang mở phía trên" width="100%">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/bangnguyen152/pulse-bar/releases/latest"><img src="https://img.shields.io/github/v/release/bangnguyen152/pulse-bar?color=2f74b8&label=phi%C3%AAn%20b%E1%BA%A3n" alt="Phiên bản mới nhất"></a>
  <a href="https://github.com/bangnguyen152/pulse-bar/actions/workflows/ci.yml"><img src="https://github.com/bangnguyen152/pulse-bar/actions/workflows/ci.yml/badge.svg?branch=master" alt="Trạng thái CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/gi%E1%BA%A5y%20ph%C3%A9p-MIT-6b6660" alt="Giấy phép MIT"></a>
</p>

<h3 align="center">
  <a href="https://github.com/bangnguyen152/pulse-bar/releases/latest/download/PulseBar-portable.zip">Tải PulseBar cho Windows 11</a>
</h3>

<p align="center">Giải nén rồi mở <code>PulseBar.exe</code>. Không cần cài đặt.</p>

## Đọc thanh trong một giây

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/guide-dark.png">
  <img src="docs/images/guide-light.png" alt="Chú thích thanh PulseBar: số trên là nhiệt độ, số dưới là mức tải, vòng tròn đầy dần theo mức tải. Số chuyển vàng từ 70 độ và đỏ từ 85 độ." width="100%">
</picture>

C là CPU, R là RAM, G là GPU. Hai ngưỡng 70° và 85° đổi được trong Cài đặt.

## Bấm vào thanh để xem kỹ hơn

<table>
  <tr>
    <td width="33%" valign="top">
      <b>Máy đang làm gì</b><br>Tải, nhiệt độ, công suất và tiền điện.<br><br>
      <img src="docs/images/panel-hot.png" alt="Bảng chi tiết khi CPU đang quá nóng">
    </td>
    <td width="33%" valign="top">
      <b>Lịch sử điện</b><br>Theo ngày, tháng, năm.<br><br>
      <img src="docs/images/panel-history.png" alt="Lịch sử điện theo ngày">
    </td>
    <td width="33%" valign="top">
      <b>Cài đặt</b><br>Sáng, tối, tuyết rơi, giá điện.<br><br>
      <img src="docs/images/panel-settings.png" alt="Màn hình cài đặt">
    </td>
  </tr>
</table>

Đọc được CPU Intel và AMD Ryzen, GPU NVIDIA và AMD Radeon. Số liệu trong ảnh là ví dụ.

Tiền điện tính theo giá sinh hoạt EVN đã gồm 8% VAT, hoặc giá bạn tự nhập. Đây là số ước tính: CPU và GPU được đo trực tiếp nếu phần cứng hỗ trợ, phần còn lại của máy tính theo mức trung bình, không gồm màn hình.

## Bật nhiệt độ CPU

<img src="docs/images/setup-sensor.png" alt="Dòng Chưa đọc được nhiệt độ CPU với nút Bật" width="392" align="right">

1. Cài driver [PawnIO](https://pawnio.eu), một lần.
2. Mở bảng chi tiết, bấm **Bật**.
3. Chọn **Yes** khi Windows hỏi quyền.

<br clear="all">

Windows chỉ cho chương trình có quyền Admin đọc cảm biến CPU. Vì vậy PulseBar đặt một bộ đọc nhỏ vào `C:\Program Files\PulseBar`. Chỉ bộ đọc đó có quyền cao, còn PulseBar chạy với quyền thường.

## Hỏi nhanh

<details>
<summary><b>Windows báo "Windows protected your PC"?</b></summary>
<br>
File chưa có chữ ký số. Nếu bạn tải từ đúng trang này, bấm <b>More info</b>, rồi <b>Run anyway</b>.
</details>

<details>
<summary><b>Cập nhật thế nào?</b></summary>
<br>
Bấm nút mũi tên tròn ở góc trên bảng chi tiết. PulseBar tải bản mới từ repo này, kiểm tra SHA-256 rồi mở lại. Cài đặt và lịch sử điện được giữ nguyên.
</details>

<details>
<summary><b>Dữ liệu nằm ở đâu, có gửi đi đâu không?</b></summary>
<br>
Cài đặt (<code>config.json</code>) và lịch sử điện (<code>energy.json</code>, kèm bản sao lưu <code>energy.backup.json</code>) nằm cạnh <code>PulseBar.exe</code>, hoặc trong <code>%AppData%\PulseBar</code> nếu thư mục đó không ghi được. Các file này không được gửi đi đâu. PulseBar chỉ dùng mạng để hỏi github.com xem có bản mới, và bạn tắt được việc này trong Cài đặt.
</details>

<details>
<summary><b>Gỡ bỏ thế nào?</b></summary>
<br>
Trong Cài đặt, tắt <b>Đọc nhiệt độ CPU</b> và <b>Mở cùng Windows</b>, bấm <b>Thoát</b>, rồi xoá thư mục.
</details>

<details>
<summary><b>Tự build từ mã nguồn?</b></summary>
<br>

Cần Node.js 22 trở lên, Rust stable và Visual Studio Build Tools (C++).

```powershell
npm ci
npm run build
cargo build --release --locked --manifest-path src-tauri/Cargo.toml
```

Chạy test:

```powershell
npm test
cargo test --lib --locked --manifest-path src-tauri/Cargo.toml
```

Phát hành: tăng số phiên bản trong `package.json`, `src-tauri/Cargo.toml` và `src-tauri/tauri.conf.json`, thêm mục vào `CHANGELOG.md`, rồi đẩy tag `vX.Y.Z`. GitHub Actions chạy toàn bộ test trước khi phát hành.

</details>

[Có gì mới](CHANGELOG.md) · [Giấy phép MIT](LICENSE) · [Thành phần bên thứ ba](THIRD-PARTY.md)
