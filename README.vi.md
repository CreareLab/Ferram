<div align="center">

<img src="assets/logo.svg" width="76" height="76" alt="Ferram logo" />

# Ferram

Ứng dụng tối ưu và dọn dẹp RAM siêu nhẹ viết bằng Rust cho Windows x64 và ARM64

[English](README.md) · **Tiếng Việt** · [简体中文](README.zh-CN.md) · [Русский](README.ru.md)

</div>

Ferram là công cụ tối ưu bộ nhớ gốc cho Windows x64 và ARM64 viết hoàn toàn bằng Rust. Ứng dụng dùng trực tiếp Win32 và DirectWrite thay vì Electron, WebView2 hay thư viện GPU nặng nề, giúp dung lượng file chạy chỉ khoảng 750 KB và mức tiêu thụ RAM khi ẩn dưới khay hệ thống chỉ vào khoảng 0.23 MB.

## Tính năng chính

- **Gọn nhẹ tối đa**: File thực thi độc lập dưới 1 MB, tiêu tốn khoảng 4.6 MB khi mở giao diện và khoảng 0.23 MB lúc chạy nền dưới System Tray với mức CPU chờ bằng 0%.
- **Hỗ trợ Windows x64 và ARM64**: Mã nguồn Rust chuẩn 64 bit không phụ thuộc kiến trúc x86, sẵn sàng biên dịch native cho cả máy tính x64 lẫn Windows trên ARM64.
- **Hỗ trợ sâu Windows Memory API**: Thu hồi Working Sets của tiến trình theo danh sách loại trừ, dọn Standby List toàn bộ hoặc ưu tiên thấp, ghi Modified Page List ra đĩa, giải phóng System File Cache, gộp trang bộ nhớ trùng lặp trên Windows 10 và 11 cùng bộ đệm Registry.
- **Giao diện Windows 11 gốc**: Hai chế độ Sáng và Tối đồng bộ thanh tiêu đề và bo góc của Windows 11, hiển thị chữ sắc nét bằng DirectWrite, logo hình học thiết kế riêng, bộ icon vector Hugeicons, khóa chạy một tiến trình duy nhất và menu chuột phải nổi đồng bộ dưới khay hệ thống.
- **Đa ngôn ngữ có sẵn**: Chuyển đổi tức thì giữa Tiếng Việt, Tiếng Anh, Tiếng Trung và Tiếng Nga cho cả giao diện, khay hệ thống và dòng lệnh CLI.
- **Tự động hóa và khởi động cùng máy**: Tự dọn RAM khi mức sử dụng vượt ngưỡng phần trăm cài đặt (có cơ chế chống dọn lặp hại SSD) hoặc dọn định kỳ theo phút. Hỗ trợ tự khởi động bằng Task Scheduler quyền quản trị không hiện UAC (khi đặt trong thư mục bảo vệ như `Program Files`) hoặc qua Registry người dùng.
- **Hỗ trợ cả giao diện và dòng lệnh**: Gồm `ferram.exe` cho màn hình chính và khay hệ thống, đi kèm `ferram-cli.exe` phục vụ viết kịch bản tự động, xuất JSON, xem tiến trình ngốn RAM và giám sát nền.

## Biên dịch từ mã nguồn

Cài sẵn bộ công cụ Rust với mục tiêu MSVC trên Windows, sau đó biên dịch bản x64 bằng lệnh:

```powershell
cargo build --release
```

Để biên dịch bản native cho Windows ARM64:

```powershell
rustup target add aarch64-pc-windows-msvc
cargo build --release --target aarch64-pc-windows-msvc
```

Các file thực thi sau khi biên dịch nằm tại `target\release\` hoặc `target\aarch64-pc-windows-msvc\release\`:

- `ferram.exe` dùng cho giao diện đồ họa và khay hệ thống
- `ferram-cli.exe` dùng cho dòng lệnh PowerShell hoặc CMD

## Cách sử dụng

### Giao diện Desktop

```powershell
.\target\release\ferram.exe
```

Để khởi chạy ẩn sẵn dưới khay hệ thống:

```powershell
.\target\release\ferram.exe --minimized
```

Ở quyền người dùng thường, Ferram đọc được đầy đủ thông số RAM và dọn Working Sets các ứng dụng người dùng. Bấm nút **Quyền Admin** trên thanh trên cùng để mở khóa dọn Standby List, Modified Page List, File Cache, gộp trang nhớ và tự khởi động quyền quản trị không hiện UAC.

### Công cụ dòng lệnh

```powershell
# Xem chi tiết RAM vật lý, Commit, Standby List, Modified List và bộ đệm hệ thống
.\target\release\ferram-cli.exe status
.\target\release\ferram-cli.exe status --json

# Dọn RAM ngay theo chế độ gentle, balanced hoặc deep
.\target\release\ferram-cli.exe clean --preset balanced
.\target\release\ferram-cli.exe clean --preset deep

# Chọn riêng từng mục dọn bộ nhớ (bao gồm cờ --kernel-ws toàn cục)
.\target\release\ferram-cli.exe clean --working-sets --standby-low
.\target\release\ferram-cli.exe clean --working-sets --kernel-ws --standby --cache

# Xem nhóm ứng dụng tiêu thụ nhiều RAM nhất
.\target\release\ferram-cli.exe top --group --limit 10

# Dọn riêng một tiến trình hoặc cả nhóm ứng dụng
.\target\release\ferram-cli.exe trim --name chrome.exe
.\target\release\ferram-cli.exe trim --pid 1234

# Giám sát nền trên terminal và tự dọn khi RAM vượt 80%
.\target\release\ferram-cli.exe watch --threshold 80 --cooldown 60

# Chỉ định ngôn ngữ hiển thị cho lệnh
.\target\release\ferram-cli.exe --lang vi status
```

## Các chế độ tối ưu

| Chế độ         | Phạm vi dọn                                                                                                     | Phù hợp khi                                                      |
| :------------- | :-------------------------------------------------------------------------------------------------------------- | :--------------------------------------------------------------- |
| **Nhẹ nhàng**  | Working Sets tiến trình (theo danh sách loại trừ) và Standby ưu tiên thấp                                       | Dùng hằng ngày, nhẹ CPU và không gây khựng ứng dụng              |
| **Cân bằng**   | Working Sets tiến trình (theo danh sách loại trừ), Standby ưu tiên thấp, File Cache và Registry Cache                                      | Nhu cầu tối ưu hằng ngày mượt mà, không gây khựng ổ đĩa (khuyên dùng) |
| **Chuyên sâu** | Toàn bộ mục Cân bằng kết hợp dọn Standby toàn bộ, gộp trang nhớ, ghi Modified Page List và Kernel Working Sets toàn cục (bỏ qua loại trừ) | Cần thu hồi RAM tối đa trước khi chạy tác vụ nặng hoặc chơi game      |

## Cấu hình

Cài đặt và lịch sử dọn được lưu tại `%APPDATA%\ferram\config.json` và `history.json`. Bạn có thể đặt một file `config.json` ngay cạnh `ferram.exe` nếu muốn sử dụng dạng portable.
