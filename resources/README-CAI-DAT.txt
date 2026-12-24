PulseBar cho Windows 11
=======================

1. Chạy
   - Giải nén vào một thư mục bạn ghi được, ví dụ Documents\PulseBar.
   - Mở PulseBar.exe. Thanh PulseBar nằm bên trái dấu ^ trên taskbar.
   - Bấm vào thanh để mở bảng chi tiết. Bấm chuột phải để có menu.

2. Đọc nhiệt độ CPU
   - Cài driver PawnIO một lần từ https://pawnio.eu
   - Trong bảng chi tiết, bấm "Bật" ở dòng "Chưa đọc được nhiệt độ CPU" và chọn Yes.
   - Bước này đặt một bộ đọc nhỏ vào C:\Program Files\PulseBar. Bản thân PulseBar
     vẫn chạy với quyền thường.

3. Gỡ bỏ
   - Trong Cài đặt: tắt "Đọc nhiệt độ CPU" và "Mở cùng Windows", rồi bấm Thoát.
   - Xoá thư mục PulseBar.

Dữ liệu (config.json, energy.json) nằm cạnh PulseBar.exe. Nếu thư mục đó không ghi
được thì nằm ở %AppData%\PulseBar.

PulseBar chỉ dùng mạng để hỏi github.com xem có bản mới. Tắt được trong Cài đặt.
