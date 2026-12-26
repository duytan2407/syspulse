# SysPulse — Giám sát CPU, GPU, FPS & OSD ngoài game (Rust)

**SysPulse** là ứng dụng giám sát phần cứng viết bằng Rust (`eframe`/`egui` + Win32/GDI + ETW + PawnIO), nhẹ, không cần mở kèm LibreHardwareMonitor và hỗ trợ hiển thị **OSD kiểu RivaTuner** khi chơi game.

## Tính năng chính

- **CPU:** Mức sử dụng tổng & từng luồng, xung nhịp, RAM, **Nhiệt độ (°C)** và **Công suất (W)** đọc trực tiếp thanh ghi **MSR/RAPL** qua driver **PawnIO** (`assets/IntelMSR.bin` nhúng sẵn).
- **GPU (NVIDIA):** Mức sử dụng (%), **Nhiệt độ (°C)**, **Công suất (W / TDP)**, VRAM, xung nhịp, tốc độ quạt (`nvml-wrapper` / fallback `nvidia-smi`).
- **FPS & Frametime (ms):** Đo theo thời gian thực qua **Windows ETW** (`Microsoft-Windows-DXGI`), tự bám cửa sổ đang focus, **không inject DLL**.
- **OSD ngoài game (kiểu RivaTuner):**
  - Cửa sổ Win32 `WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE` (xuyên chuột, không cướp focus, an toàn với Anti-Cheat).
  - **8 vị trí hiển thị** (lưới 3×3: Trên trái/giữa/phải, Giữa trái/phải, Dưới trái/giữa/phải) + tinh chỉnh lề X/Y.
  - **3 kiểu hiển thị:** `Dọc (RTSS)`, `Ngang (1 dòng)`, `Biểu đồ (Đồ thị)` (sparkline trực tiếp cho FPS, CPU %, GPU %).
  - Phím tắt toàn cục **`Ctrl + Shift + O`** để ẩn/hiện nhanh.
  - Tùy chọn **`Hook Exclusive Fullscreen (DX11/DX12)`** (`hook/syspulse_hook.dll`) cho game offline không Anti-Cheat.

## Cấu trúc dự án

```text
hw-monitor/
├── Cargo.toml
├── build.rs                 # Nhúng UAC manifest (requireAdministrator)
├── assets/
│   └── IntelMSR.bin         # Module PawnIO đã ký số
├── hook/                    # Crate DLL hook DX11 & DX12 (D3D11On12) cho Exclusive Fullscreen
│   ├── Cargo.toml
│   └── src/lib.rs
├── src/
│   ├── main.rs              # Khởi tạo app & font tiếng Việt
│   ├── app.rs               # Giao diện chính & bảng cài đặt OSD 3x3
│   ├── charts.rs            # Biểu đồ thời gian thực & dark theme
│   ├── collector.rs         # Luồng đọc PawnIO / sysinfo / NVML / ETW FPS
│   ├── fps.rs               # Đo FPS & Frametime qua ETW (Microsoft-Windows-DXGI)
│   ├── metrics.rs           # Struct dữ liệu & chuỗi lịch sử
│   ├── overlay.rs           # Cửa sổ OSD Win32 thuần Rust (Dọc / Ngang / Biểu đồ)
│   ├── pawnio.rs            # Giao tiếp driver PawnIO (MSR/RAPL)
│   └── shared_osd.rs        # Shared Memory & nạp syspulse_hook.dll khi bật hook
├── README.md
└── HUONG_DAN.md             # Hướng dẫn sử dụng & xử lý sự cố chi tiết
```

## Build từ mã nguồn (Windows)

Yêu cầu: **Rust** + **Visual Studio Build Tools (MSVC x64)** + driver **PawnIO** (`winget install namazso.PawnIO`).

```powershell
# 1. Build DLL hook trước (để nhúng vào hw-monitor.exe)
cargo build --release --manifest-path hook\Cargo.toml

# 2. Build SysPulse
cargo build --release
```

File thực thi nằm tại `target\release\hw-monitor.exe`. Xem hướng dẫn sử dụng chi tiết tại [HUONG_DAN.md](HUONG_DAN.md).
