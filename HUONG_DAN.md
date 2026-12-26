# Hướng dẫn sử dụng SysPulse

Tài liệu này hướng dẫn cài đặt, sử dụng **SysPulse** và **OSD ngoài game** (FPS, CPU, GPU, RAM, VRAM).

---

## 1. Yêu cầu hệ thống

- **Hệ điều hành:** Windows 10 / Windows 11 (64-bit).
- **Driver đọc nhiệt độ & công suất CPU Intel:** cài **PawnIO** (chỉ cần cài 1 lần):
  ```powershell
  winget install namazso.PawnIO
  ```
- **GPU NVIDIA:** đã cài driver NVIDIA (`nvml.dll` có sẵn theo driver).
- **Quyền chạy:** Nhấp đúp `hw-monitor.exe`, bấm **Yes** ở hộp thoại UAC (cần quyền Administrator để đọc thanh ghi MSR/RAPL và mở phiên đo FPS ETW).

---

## 2. Giao diện chính & Điều khiển

- **Chu kỳ:** tốc độ lấy mẫu (`0.5s`, `1.0s`, `2.0s`). Khuyến nghị `1.0s` để nhẹ nhất cho phần cứng.
- **Khung:** khoảng thời gian hiển thị trên biểu đồ (`30` – `300` giây).
- **Tạm dừng / Tiếp tục** & **Xóa biểu đồ:** điều khiển ghi dữ liệu biểu đồ.
- **Thông tin cảm biến CPU** (góc dưới phải): kiểm tra trạng thái kết nối `PawnIO` hoặc nguồn dự phòng `LibreHardwareMonitor (LHM:8085)`.

---

## 3. Sử dụng OSD ngoài game (kiểu RivaTuner)

Ngay trên giao diện chính có bảng **Hiển thị OSD ngoài game** (có thể thu gọn/mở lại bằng nút **`Ẩn OSD ▾`** / **`Cài đặt OSD`**):

- **Phím tắt toàn cục:** **`Ctrl + Shift + O`** để ẩn/hiện OSD ngay cả khi đang ở trong game.
- **Kiểu hiển thị:**
  - **`Dọc (RTSS)`**: xếp từng dòng gọn gàng (FPS, CPU, GPU, RAM, VRAM).
  - **`Ngang (1 dòng)`**: thu gọn thành 1 thanh ngang trên cạnh màn hình.
  - **`Biểu đồ (Đồ thị)`**: hiển thị số liệu kèm đồ thị đường trực tiếp cho **FPS**, **CPU %**, **GPU %**.
- **Vị trí hiển thị (Lưới 3×3):** chọn trực tiếp **Trên trái / Trên giữa / Trên phải / Giữa trái / Giữa phải / Dưới trái / Dưới giữa / Dưới phải**, kết hợp **Lề X / Lề Y** để đẩy sát hoặc lùi vào tùy ý.
- **Tùy biến:** chỉnh **Cỡ chữ (`11–32px`)**, **Độ mờ nền (`35–100%`)**, và tích chọn các thông số muốn hiện (`FPS`, `CPU`, `GPU`, `RAM`, `VRAM`, `Xung nhịp & Quạt`).

---

## 4. Lưu ý khi chơi game & Anti-Cheat

### Game online có Anti-Cheat (VALORANT / Vanguard, EAC, BattlEye...)
1. **Bỏ tích** mục **`Hook Exclusive Fullscreen (DX11/DX12)`** (mặc định đã tắt sẵn).
2. Trong cài đặt đồ họa của game, chọn **Display Mode = `Windowed Fullscreen` (hoặc `Borderless`)**.
3. *(Trên Windows 11)* Bật **Settings → System → Display → Graphics → Change default graphics settings → Optimizations for windowed games** để độ trễ tương đương Exclusive Fullscreen.
4. Lúc này **SysPulse OSD** nổi trên game hoàn toàn an toàn vì **không inject DLL** vào tiến trình game.

### Game offline không có Anti-Cheat (muốn hiện cả Exclusive Fullscreen)
- Tích chọn **`Hook Exclusive Fullscreen (DX11/DX12)`** trong bảng **Cài đặt OSD**.
- Khi vào game 64-bit chạy toàn màn hình DX11/DX12, SysPulse tự nạp `syspulse_hook.dll` để vẽ OSD trực tiếp lên khung hình game.

---

## 5. Build lại từ mã nguồn & Đẩy lên GitHub

### Build trên Windows (MSVC x64)
```powershell
cd C:\Users\Tan\hw-monitor
cargo build --release --manifest-path hook\Cargo.toml
cargo build --release
```

### Đẩy code lên GitHub (nếu máy chưa cài Git)
1. Cài Git:
   ```powershell
   winget install Git.Git
   ```
2. Khởi tạo repo & đẩy lên GitHub:
   ```powershell
   cd C:\Users\Tan\hw-monitor
   git init
   git add .
   git commit -m "Initial commit: SysPulse HW Monitor + OSD + ETW FPS"
   git branch -M main
   git remote add origin https://github.com/<username>/<repo-name>.git
   git push -u origin main
   ```
