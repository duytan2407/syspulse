#![allow(non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;

// ============================================================================
// Shared Memory Layout (phải khớp 100% với src/shared_osd.rs)
// ============================================================================

pub const SHARED_MEM_MAGIC: u32 = 0x5350_4F53; // "SPOS"
pub const SHARED_MEM_VERSION: u32 = 2;
pub const MAX_OSD_LINES: usize = 8;
pub const MAX_OSD_SEGS: usize = 8;
pub const MAX_SEG_TEXT: usize = 48;
pub const MAX_OSD_GRAPHS: usize = 3;
pub const MAX_GRAPH_POINTS: usize = 48;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SharedGraph {
    pub color_rgb: u32,
    pub max_val: f32,
    pub len: u32,
    pub values: [f32; MAX_GRAPH_POINTS],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SharedSegment {
    pub color_rgb: u32, // 0x00BBGGRR (Win32 COLORREF)
    pub len: u32,
    pub text: [u8; MAX_SEG_TEXT],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SharedOsdLine {
    pub seg_count: u32,
    pub segs: [SharedSegment; MAX_OSD_SEGS],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SharedOsdData {
    pub magic: u32,
    pub version: u32,
    pub seq: u64,
    pub enabled: u32,
    pub position: u32, // 0=TL, 1=TR, 2=BL, 3=BR
    pub font_size: i32,
    pub opacity_pct: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub line_count: u32,
    pub lines: [SharedOsdLine; MAX_OSD_LINES],
    pub graph_count: u32,
    pub graphs: [SharedGraph; MAX_OSD_GRAPHS],
}

// ============================================================================
// Win32 / COM FFI
// ============================================================================

type Hwnd = *mut c_void;
type Hmodule = *mut c_void;
type Handle = *mut c_void;
type Hdc = *mut c_void;
type Hbitmap = *mut c_void;
type Hgdiobj = *mut c_void;
type Hresult = i32;
type Bool = i32;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const IID_ID3D11DEVICE: Guid = Guid {
    data1: 0xDB6F_6DDB,
    data2: 0xAC77,
    data3: 0x4E88,
    data4: [0x82, 0x53, 0x81, 0x9D, 0xF9, 0xBB, 0xF1, 0x40],
};
const IID_ID3D11TEXTURE2D: Guid = Guid {
    data1: 0x6F15_AAF2,
    data2: 0xD208,
    data3: 0x4E89,
    data4: [0x9A, 0xB4, 0x48, 0x95, 0x35, 0xD3, 0x4F, 0x9C],
};
const IID_ID3D11RESOURCE: Guid = Guid {
    data1: 0xDC8E_63F3,
    data2: 0xD12B,
    data3: 0x4952,
    data4: [0xB4, 0x7B, 0x5E, 0x45, 0x02, 0x6A, 0x86, 0x2D],
};
const IID_ID3D12DEVICE: Guid = Guid {
    data1: 0x1898_19F1,
    data2: 0x1DB6,
    data3: 0x4B57,
    data4: [0xBE, 0x54, 0x18, 0x21, 0x33, 0x9B, 0x85, 0xF7],
};
const IID_ID3D12RESOURCE: Guid = Guid {
    data1: 0x6964_42BE,
    data2: 0xA72E,
    data3: 0x4059,
    data4: [0xBC, 0x79, 0x5B, 0x5C, 0x98, 0x04, 0x0F, 0xAD],
};
const IID_IDXGISWAPCHAIN3: Guid = Guid {
    data1: 0x94D9_9BDB,
    data2: 0xF1F8,
    data3: 0x4AB0,
    data4: [0xB2, 0x36, 0x7D, 0xA0, 0x17, 0x0E, 0xDA, 0xB1],
};
const IID_ID3D11ON12DEVICE: Guid = Guid {
    data1: 0x8561_1E73,
    data2: 0x70A9,
    data3: 0x490E,
    data4: [0x96, 0x14, 0xA9, 0xE3, 0x02, 0x77, 0x79, 0x04],
};

#[repr(C)]
struct WndClassExW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: Hmodule,
    h_icon: *mut c_void,
    h_cursor: *mut c_void,
    hbr_background: *mut c_void,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: *mut c_void,
}

#[repr(C)]
struct DxgiModeDesc {
    width: u32,
    height: u32,
    refresh_num: u32,
    refresh_den: u32,
    format: u32,
    scanline_ordering: u32,
    scaling: u32,
}

#[repr(C)]
struct DxgiSampleDesc {
    count: u32,
    quality: u32,
}

#[repr(C)]
struct DxgiSwapChainDesc {
    buffer_desc: DxgiModeDesc,
    sample_desc: DxgiSampleDesc,
    buffer_usage: u32,
    buffer_count: u32,
    output_window: Hwnd,
    windowed: Bool,
    swap_effect: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct D3d11Viewport {
    top_left_x: f32,
    top_left_y: f32,
    width: f32,
    height: f32,
    min_depth: f32,
    max_depth: f32,
}

#[repr(C)]
struct D3d11BufferDesc {
    byte_width: u32,
    usage: u32,
    bind_flags: u32,
    cpu_access_flags: u32,
    misc_flags: u32,
    structure_byte_stride: u32,
}

#[repr(C)]
struct D3d11SubresourceData {
    sys_mem: *const c_void,
    sys_mem_pitch: u32,
    sys_mem_slice_pitch: u32,
}

#[repr(C)]
struct D3d11Texture2dDesc {
    width: u32,
    height: u32,
    mip_levels: u32,
    array_size: u32,
    format: u32,
    sample_desc: DxgiSampleDesc,
    usage: u32,
    bind_flags: u32,
    cpu_access_flags: u32,
    misc_flags: u32,
}

#[repr(C)]
struct D3d11RenderTargetBlendDesc {
    blend_enable: Bool,
    src_blend: u32,
    dest_blend: u32,
    blend_op: u32,
    src_blend_alpha: u32,
    dest_blend_alpha: u32,
    blend_op_alpha: u32,
    render_target_write_mask: u8,
}

#[repr(C)]
struct D3d11BlendDesc {
    alpha_to_coverage_enable: Bool,
    independent_blend_enable: Bool,
    render_target: [D3d11RenderTargetBlendDesc; 8],
}

#[repr(C)]
struct D3d11RasterizerDesc {
    fill_mode: u32,
    cull_mode: u32,
    front_counter_clockwise: Bool,
    depth_bias: i32,
    depth_bias_clamp: f32,
    slope_scaled_depth_bias: f32,
    depth_clip_enable: Bool,
    scissor_enable: Bool,
    multisample_enable: Bool,
    antialiased_line_enable: Bool,
}

#[repr(C)]
struct D3d11SamplerDesc {
    filter: u32,
    address_u: u32,
    address_v: u32,
    address_w: u32,
    mip_lod_bias: f32,
    max_anisotropy: u32,
    comparison_func: u32,
    border_color: [f32; 4],
    min_lod: f32,
    max_lod: f32,
}

#[repr(C)]
struct D3d11InputElementDesc {
    semantic_name: *const u8,
    semantic_index: u32,
    format: u32,
    input_slot: u32,
    aligned_byte_offset: u32,
    input_slot_class: u32,
    instance_data_step_rate: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Vertex {
    x: f32,
    y: f32,
    u: f32,
    v: f32,
}

#[repr(C)]
struct D3d12CommandQueueDesc {
    queue_type: u32,
    priority: i32,
    flags: u32,
    node_mask: u32,
}

#[repr(C)]
struct D3d11ResourceFlags {
    bind_flags: u32,
    misc_flags: u32,
    cpu_access_flags: u32,
    structure_byte_stride: u32,
}

#[repr(C)]
struct BitmapInfoHeader {
    bi_size: u32,
    bi_width: i32,
    bi_height: i32,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: u32,
    bi_size_image: u32,
    bi_x_pels_per_meter: i32,
    bi_y_pels_per_meter: i32,
    bi_clr_used: u32,
    bi_clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    bmi_header: BitmapInfoHeader,
    bmi_colors: [u32; 1],
}

#[repr(C)]
struct Size {
    cx: i32,
    cy: i32,
}

#[link(name = "kernel32")]
extern "system" {
    fn DisableThreadLibraryCalls(h_lib_module: Hmodule) -> Bool;
    fn GetModuleHandleW(lp_module_name: *const u16) -> Hmodule;
    fn LoadLibraryW(lp_lib_file_name: *const u16) -> Hmodule;
    fn GetProcAddress(h_module: Hmodule, lp_proc_name: *const u8) -> *const c_void;
    fn VirtualProtect(
        lp_address: *mut c_void,
        dw_size: usize,
        fl_new_protect: u32,
        lpfl_old_protect: *mut u32,
    ) -> Bool;
    fn OpenFileMappingW(dw_desired_access: u32, b_inherit_handle: Bool, lp_name: *const u16) -> Handle;
    fn MapViewOfFile(
        h_file_mapping_object: Handle,
        dw_desired_access: u32,
        dw_file_offset_high: u32,
        dw_file_offset_low: u32,
        dw_number_of_bytes_to_map: usize,
    ) -> *const c_void;
    fn UnmapViewOfFile(lp_base_address: *const c_void) -> Bool;
    fn CloseHandle(h_object: Handle) -> Bool;
    fn Sleep(dw_milliseconds: u32);
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(wc: *const WndClassExW) -> u16;
    fn UnregisterClassW(lp_class_name: *const u16, h_instance: Hmodule) -> Bool;
    fn CreateWindowExW(
        dw_ex_style: u32,
        lp_class_name: *const u16,
        lp_window_name: *const u16,
        dw_style: u32,
        x: i32,
        y: i32,
        n_width: i32,
        n_height: i32,
        h_wnd_parent: Hwnd,
        h_menu: *mut c_void,
        h_instance: Hmodule,
        lp_param: *mut c_void,
    ) -> Hwnd;
    fn DestroyWindow(hwnd: Hwnd) -> Bool;
    fn DefWindowProcW(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> isize;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(hdc: Hdc) -> Hdc;
    fn DeleteDC(hdc: Hdc) -> Bool;
    fn CreateDIBSection(
        hdc: Hdc,
        pbmi: *const BitmapInfo,
        usage: u32,
        ppv_bits: *mut *mut u32,
        h_section: Handle,
        offset: u32,
    ) -> Hbitmap;
    fn SelectObject(hdc: Hdc, obj: Hgdiobj) -> Hgdiobj;
    fn DeleteObject(obj: Hgdiobj) -> Bool;
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike_out: u32,
        char_set: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_and_family: u32,
        face_name: *const u16,
    ) -> Hgdiobj;
    fn SetTextColor(hdc: Hdc, color: u32) -> u32;
    fn SetBkMode(hdc: Hdc, mode: i32) -> i32;
    fn TextOutW(hdc: Hdc, x: i32, y: i32, lp_string: *const u16, c: i32) -> Bool;
    fn GetTextExtentPoint32W(hdc: Hdc, lp_string: *const u16, c: i32, lp_size: *mut Size) -> Bool;
}

// ============================================================================
// COM Helpers
// ============================================================================

#[inline]
unsafe fn vtbl(obj: *mut c_void) -> *mut usize {
    *(obj as *mut *mut usize)
}

#[inline]
unsafe fn com_release(obj: *mut c_void) {
    if !obj.is_null() {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 =
            std::mem::transmute(*vtbl(obj).add(2));
        f(obj);
    }
}

#[inline]
unsafe fn com_query(obj: *mut c_void, iid: &Guid, out: *mut *mut c_void) -> Hresult {
    let f: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hresult =
        std::mem::transmute(*vtbl(obj).add(0));
    f(obj, iid as *const Guid, out)
}

// ============================================================================
// Global Hook State
// ============================================================================

static MODULE_HANDLE: AtomicUsize = AtomicUsize::new(0);
static IN_PRESENT: AtomicBool = AtomicBool::new(false);

static SWAPCHAIN_VTABLE: AtomicUsize = AtomicUsize::new(0);
static ORIG_PRESENT: AtomicUsize = AtomicUsize::new(0);
static ORIG_RESIZE_BUFFERS: AtomicUsize = AtomicUsize::new(0);

static CMD_QUEUE_VTABLE: AtomicUsize = AtomicUsize::new(0);
static ORIG_EXEC_CMD_LISTS: AtomicUsize = AtomicUsize::new(0);
static LAST_D3D12_QUEUE: AtomicUsize = AtomicUsize::new(0);

static SHARED_VIEW: AtomicUsize = AtomicUsize::new(0);
static SHARED_HANDLE: AtomicIsize = AtomicIsize::new(0);

static RENDERER: Mutex<Option<OverlayRenderer>> = Mutex::new(None);

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn get_shared_data() -> Option<&'static SharedOsdData> {
    let mut view = SHARED_VIEW.load(Ordering::Acquire);
    if view == 0 {
        let name = to_wide("Local\\SysPulseOSD_v1");
        let h = OpenFileMappingW(0x0004 /* FILE_MAP_READ */, 0, name.as_ptr());
        if h.is_null() {
            return None;
        }
        let ptr = MapViewOfFile(h, 0x0004, 0, 0, std::mem::size_of::<SharedOsdData>());
        if ptr.is_null() {
            CloseHandle(h);
            return None;
        }
        SHARED_HANDLE.store(h as isize, Ordering::Release);
        SHARED_VIEW.store(ptr as usize, Ordering::Release);
        view = ptr as usize;
    }
    let data = &*(view as *const SharedOsdData);
    if data.magic != SHARED_MEM_MAGIC || data.version != SHARED_MEM_VERSION {
        return None;
    }
    Some(data)
}

// ============================================================================
// CPU Software Rasterizer (GDI text -> crisp premultiplied/straight BGRA)
// ============================================================================

struct CpuBitmap {
    width: u32,
    height: u32,
    pixels: Vec<u32>, // 0xAARRGGBB (DXGI_FORMAT_B8G8R8A8_UNORM in little-endian u32)
}

fn render_osd_bitmap(data: &SharedOsdData) -> CpuBitmap {
    let line_count = (data.line_count as usize).clamp(1, MAX_OSD_LINES);
    let font_size = data.font_size.clamp(11, 32);
    let line_gap = 4i32;
    let pad_x = 12i32;
    let pad_y = 8i32;

    unsafe {
        let hdc = CreateCompatibleDC(null_mut());
        let face = to_wide("Consolas");
        let font = CreateFontW(
            -font_size,
            0,
            0,
            0,
            700, // FW_BOLD
            0,
            0,
            0,
            1, // DEFAULT_CHARSET
            0,
            0,
            4, // ANTIALIASED_QUALITY
            1, // FIXED_PITCH
            face.as_ptr(),
        );
        let old_font = SelectObject(hdc, font);

        let mut max_w = 60i32;
        let mut line_h = font_size + 2;
        let mut sz = Size { cx: 0, cy: 0 };

        for i in 0..line_count {
            let line = &data.lines[i];
            let seg_count = (line.seg_count as usize).min(MAX_OSD_SEGS);
            let mut w = 0i32;
            for j in 0..seg_count {
                let seg = &line.segs[j];
                let len = (seg.len as usize).min(MAX_SEG_TEXT);
                if let Ok(s) = std::str::from_utf8(&seg.text[..len]) {
                    let wide: Vec<u16> = s.encode_utf16().collect();
                    if !wide.is_empty() {
                        GetTextExtentPoint32W(hdc, wide.as_ptr(), wide.len() as i32, &mut sz);
                        w += sz.cx;
                        if sz.cy > line_h {
                            line_h = sz.cy;
                        }
                    }
                }
            }
            if w > max_w {
                max_w = w;
            }
        }

        let g_count = (data.graph_count as usize).min(MAX_OSD_GRAPHS);
        if g_count > 0 {
            max_w = max_w.max(210);
        }
        let plot_h = 26i32;
        let plot_gap = 5i32;
        let graphs_h = if g_count > 0 {
            6 + g_count as i32 * plot_h + (g_count as i32 - 1) * plot_gap
        } else {
            0
        };

        let total_w = (max_w + pad_x * 2).max(64) as u32;
        let total_h = (line_count as i32 * line_h
            + (line_count as i32 - 1) * line_gap
            + graphs_h
            + pad_y * 2)
            .max(24) as u32;

        // Tạo DIB 32-bit để vẽ chữ trắng trên nền đen rồi trộn alpha mượt.
        let mut bmi: BitmapInfo = std::mem::zeroed();
        bmi.bmi_header.bi_size = std::mem::size_of::<BitmapInfoHeader>() as u32;
        bmi.bmi_header.bi_width = total_w as i32;
        bmi.bmi_header.bi_height = -(total_h as i32); // top-down
        bmi.bmi_header.bi_planes = 1;
        bmi.bmi_header.bi_bit_count = 32;
        bmi.bmi_header.bi_compression = 0; // BI_RGB

        let mut dib_bits: *mut u32 = null_mut();
        let dib = CreateDIBSection(hdc, &bmi, 0, &mut dib_bits, null_mut(), 0);
        let old_bmp = SelectObject(hdc, dib as Hgdiobj);
        SetBkMode(hdc, 1 /* TRANSPARENT */);

        // Nền tối bo góc + thanh accent xanh bên trái.
        let bg_alpha = ((data.opacity_pct.clamp(35, 100) as f32 / 100.0) * 255.0).round() as u32;
        let mut out = vec![0u32; (total_w * total_h) as usize];
        let radius = 6i32;

        for y in 0..total_h as i32 {
            for x in 0..total_w as i32 {
                let dx = if x < radius {
                    radius - x
                } else if x >= total_w as i32 - radius {
                    x - (total_w as i32 - 1 - radius)
                } else {
                    0
                };
                let dy = if y < radius {
                    radius - y
                } else if y >= total_h as i32 - radius {
                    y - (total_h as i32 - 1 - radius)
                } else {
                    0
                };
                if dx * dx + dy * dy <= radius * radius {
                    let idx = (y as u32 * total_w + x as u32) as usize;
                    if x < 3 && y >= 5 && y < total_h as i32 - 5 {
                        // Thanh accent xanh dương (#38BDF8)
                        out[idx] = (255 << 24) | (56 << 16) | (189 << 8) | 248;
                    } else {
                        // Nền tối (#0D1117)
                        out[idx] = (bg_alpha << 24) | (13 << 16) | (17 << 8) | 23;
                    }
                }
            }
        }

        // Vẽ từng segment bằng chữ trắng để lấy coverage chống răng cưa.
        if !dib_bits.is_null() {
            let total_px = (total_w * total_h) as usize;
            std::ptr::write_bytes(dib_bits, 0, total_px);
            SetTextColor(hdc, 0x00FF_FFFF);

            let mut seg_rects: Vec<(i32, i32, i32, i32, u32)> = Vec::new();
            let mut y = pad_y;
            for i in 0..line_count {
                let line = &data.lines[i];
                let seg_count = (line.seg_count as usize).min(MAX_OSD_SEGS);
                let mut x = pad_x;
                for j in 0..seg_count {
                    let seg = &line.segs[j];
                    let len = (seg.len as usize).min(MAX_SEG_TEXT);
                    if let Ok(s) = std::str::from_utf8(&seg.text[..len]) {
                        let wide: Vec<u16> = s.encode_utf16().collect();
                        if !wide.is_empty() {
                            TextOutW(hdc, x, y, wide.as_ptr(), wide.len() as i32);
                            GetTextExtentPoint32W(hdc, wide.as_ptr(), wide.len() as i32, &mut sz);
                            seg_rects.push((x, y, x + sz.cx, y + line_h, seg.color_rgb));
                            x += sz.cx;
                        }
                    }
                }
                y += line_h + line_gap;
            }

            let dib_slice = std::slice::from_raw_parts(dib_bits, total_px);
            for (x0, y0, x1, y1, color_rgb) in seg_rects {
                let r_fg = color_rgb & 0xFF;
                let g_fg = (color_rgb >> 8) & 0xFF;
                let b_fg = (color_rgb >> 16) & 0xFF;

                let x_start = x0.max(0) as u32;
                let x_end = (x1.min(total_w as i32)).max(0) as u32;
                let y_start = y0.max(0) as u32;
                let y_end = (y1.min(total_h as i32)).max(0) as u32;

                for py in y_start..y_end {
                    for px in x_start..x_end {
                        let idx = (py * total_w + px) as usize;
                        let cov = (dib_slice[idx] & 0xFF) as u32; // B=G=R từ chữ trắng
                        if cov > 0 {
                            let bg = out[idx];
                            let a_bg = (bg >> 24) & 0xFF;
                            let r_bg = (bg >> 16) & 0xFF;
                            let g_bg = (bg >> 8) & 0xFF;
                            let b_bg = bg & 0xFF;

                            let inv = 255 - cov;
                            let r = (r_fg * cov + r_bg * inv) / 255;
                            let g = (g_fg * cov + g_bg * inv) / 255;
                            let b = (b_fg * cov + b_bg * inv) / 255;
                            let a = a_bg.max(cov);
                            out[idx] = (a << 24) | (r << 16) | (g << 8) | b;
                        }
                    }
                }
            }
        }

        SelectObject(hdc, old_bmp);
        DeleteObject(dib as Hgdiobj);
        SelectObject(hdc, old_font);
        DeleteObject(font);
        DeleteDC(hdc);

        // Vẽ biểu đồ sparkline (nếu đang bật chế độ Biểu đồ).
        if g_count > 0 {
            let plot_x = 12i32;
            let plot_w = (total_w as i32 - 24).max(80);
            let mut gy = pad_y + line_count as i32 * (line_h + line_gap) + 4;
            for gi in 0..g_count {
                let g = &data.graphs[gi];
                let r_fg = g.color_rgb & 0xFF;
                let g_fg = (g.color_rgb >> 8) & 0xFF;
                let b_fg = (g.color_rgb >> 16) & 0xFF;
                let line_col = (255u32 << 24) | (r_fg << 16) | (g_fg << 8) | b_fg;
                let plot_bg = (bg_alpha.max(200) << 24) | (9 << 16) | (13 << 8) | 20;
                let border_col = (255u32 << 24) | (52 << 16) | (68 << 8) | 90;
                let mid_col = (255u32 << 24) | (32 << 16) | (42 << 8) | 58;

                for py in gy..(gy + plot_h) {
                    if py < 0 || py >= total_h as i32 {
                        continue;
                    }
                    for px in plot_x..(plot_x + plot_w) {
                        if px < 0 || px >= total_w as i32 {
                            continue;
                        }
                        let idx = (py as u32 * total_w + px as u32) as usize;
                        if py == gy || py == gy + plot_h - 1 || px == plot_x || px == plot_x + plot_w - 1 {
                            out[idx] = border_col;
                        } else if py == gy + plot_h / 2 {
                            out[idx] = mid_col;
                        } else {
                            out[idx] = plot_bg;
                        }
                    }
                }

                let n = (g.len as usize).min(MAX_GRAPH_POINTS);
                if n >= 2 && g.max_val > 0.0 {
                    let inner_w = (plot_w - 4).max(1) as f32;
                    let inner_h = (plot_h - 4).max(1) as f32;
                    let mut prev: Option<(i32, i32)> = None;
                    for k in 0..n {
                        let fx = k as f32 / (n - 1) as f32;
                        let fy = (g.values[k] / g.max_val).clamp(0.0, 1.0);
                        let px = plot_x + 2 + (fx * inner_w).round() as i32;
                        let py = gy + plot_h - 2 - (fy * inner_h).round() as i32;
                        if let Some((x0, y0)) = prev {
                            let steps = (px - x0).abs().max((py - y0).abs()).max(1);
                            for s in 0..=steps {
                                let t = s as f32 / steps as f32;
                                let lx = (x0 as f32 + (px - x0) as f32 * t).round() as i32;
                                let ly = (y0 as f32 + (py - y0) as f32 * t).round() as i32;
                                for dy in 0..=1 {
                                    let yy = ly + dy;
                                    if lx >= plot_x + 1 && lx < plot_x + plot_w - 1 && yy >= gy + 1 && yy < gy + plot_h - 1 {
                                        out[(yy as u32 * total_w + lx as u32) as usize] = line_col;
                                    }
                                }
                            }
                        }
                        prev = Some((px, py));
                    }
                }
                gy += plot_h + plot_gap;
            }
        }

        CpuBitmap {
            width: total_w,
            height: total_h,
            pixels: out,
        }
    }
}

// ============================================================================
// DX11 + D3D11On12 Overlay Renderer
// ============================================================================

const HLSL_VS: &[u8] = b"
struct VSIn { float2 pos : POSITION; float2 uv : TEXCOORD0; };
struct VSOut { float4 pos : SV_POSITION; float2 uv : TEXCOORD0; };
VSOut main(VSIn i) {
    VSOut o;
    o.pos = float4(i.pos, 0.0, 1.0);
    o.uv = i.uv;
    return o;
}
\0";

const HLSL_PS: &[u8] = b"
Texture2D tex0 : register(t0);
SamplerState samp0 : register(s0);
float4 main(float4 pos : SV_POSITION, float2 uv : TEXCOORD0) : SV_Target {
    return tex0.Sample(samp0, uv);
}
\0";

struct OverlayRenderer {
    // D3D11 core
    d3d11_device: *mut c_void,
    d3d11_ctx: *mut c_void,
    // D3D11On12 (nếu là game DX12)
    is_dx12: bool,
    d3d11on12: *mut c_void,
    dx12_wrapped: Vec<*mut c_void>,
    dx12_rtvs: Vec<*mut c_void>,
    // DX11 RTV đơn
    dx11_rtv: *mut c_void,
    // Pipeline objects
    vs: *mut c_void,
    ps: *mut c_void,
    input_layout: *mut c_void,
    vb: *mut c_void,
    blend_state: *mut c_void,
    rast_state: *mut c_void,
    sampler: *mut c_void,
    // OSD Texture cache
    osd_tex: *mut c_void,
    osd_srv: *mut c_void,
    osd_w: u32,
    osd_h: u32,
    last_seq: u64,
}

unsafe impl Send for OverlayRenderer {}

impl OverlayRenderer {
    unsafe fn release_targets(&mut self) {
        com_release(self.dx11_rtv);
        self.dx11_rtv = null_mut();
        for rtv in self.dx12_rtvs.drain(..) {
            com_release(rtv);
        }
        for res in self.dx12_wrapped.drain(..) {
            com_release(res);
        }
    }

    unsafe fn release_all(&mut self) {
        self.release_targets();
        com_release(self.osd_srv);
        com_release(self.osd_tex);
        com_release(self.sampler);
        com_release(self.rast_state);
        com_release(self.blend_state);
        com_release(self.vb);
        com_release(self.input_layout);
        com_release(self.ps);
        com_release(self.vs);
        com_release(self.d3d11on12);
        com_release(self.d3d11_ctx);
        com_release(self.d3d11_device);
    }

    unsafe fn compile_shader(src: &[u8], entry: &[u8], target: &[u8]) -> Option<*mut c_void> {
        let name = to_wide("d3dcompiler_47.dll");
        let mut h = GetModuleHandleW(name.as_ptr());
        if h.is_null() {
            h = LoadLibraryW(name.as_ptr());
        }
        if h.is_null() {
            return None;
        }
        let proc = GetProcAddress(h, b"D3DCompile\0".as_ptr());
        if proc.is_null() {
            return None;
        }
        type FnD3dCompile = unsafe extern "system" fn(
            *const c_void,
            usize,
            *const u8,
            *const c_void,
            *const c_void,
            *const u8,
            *const u8,
            u32,
            u32,
            *mut *mut c_void,
            *mut *mut c_void,
        ) -> Hresult;
        let compile: FnD3dCompile = std::mem::transmute(proc);
        let mut blob: *mut c_void = null_mut();
        let mut err: *mut c_void = null_mut();
        let hr = compile(
            src.as_ptr() as *const c_void,
            src.len() - 1,
            null(),
            null(),
            null(),
            entry.as_ptr(),
            target.as_ptr(),
            0,
            0,
            &mut blob,
            &mut err,
        );
        com_release(err);
        if hr < 0 || blob.is_null() {
            com_release(blob);
            return None;
        }
        Some(blob)
    }

    unsafe fn blob_ptr(blob: *mut c_void) -> (*const c_void, usize) {
        let get_ptr: unsafe extern "system" fn(*mut c_void) -> *const c_void =
            std::mem::transmute(*vtbl(blob).add(3));
        let get_size: unsafe extern "system" fn(*mut c_void) -> usize =
            std::mem::transmute(*vtbl(blob).add(4));
        (get_ptr(blob), get_size(blob))
    }

    unsafe fn init_pipeline(d3d11_device: *mut c_void, d3d11_ctx: *mut c_void, is_dx12: bool, d3d11on12: *mut c_void) -> Option<Self> {
        let vs_blob = Self::compile_shader(HLSL_VS, b"main\0", b"vs_4_0\0")?;
        let ps_blob = Self::compile_shader(HLSL_PS, b"main\0", b"ps_4_0\0");
        let Some(ps_blob) = ps_blob else {
            com_release(vs_blob);
            return None;
        };

        let (vs_ptr, vs_len) = Self::blob_ptr(vs_blob);
        let (ps_ptr, ps_len) = Self::blob_ptr(ps_blob);

        let create_vs: unsafe extern "system" fn(*mut c_void, *const c_void, usize, *mut c_void, *mut *mut c_void) -> Hresult =
            std::mem::transmute(*vtbl(d3d11_device).add(12));
        let create_ps: unsafe extern "system" fn(*mut c_void, *const c_void, usize, *mut c_void, *mut *mut c_void) -> Hresult =
            std::mem::transmute(*vtbl(d3d11_device).add(15));
        let create_il: unsafe extern "system" fn(*mut c_void, *const D3d11InputElementDesc, u32, *const c_void, usize, *mut *mut c_void) -> Hresult =
            std::mem::transmute(*vtbl(d3d11_device).add(11));

        let mut vs: *mut c_void = null_mut();
        let mut ps: *mut c_void = null_mut();
        let mut il: *mut c_void = null_mut();

        let hr1 = create_vs(d3d11_device, vs_ptr, vs_len, null_mut(), &mut vs);
        let hr2 = create_ps(d3d11_device, ps_ptr, ps_len, null_mut(), &mut ps);

        let elems = [
            D3d11InputElementDesc {
                semantic_name: b"POSITION\0".as_ptr(),
                semantic_index: 0,
                format: 16, // DXGI_FORMAT_R32G32_FLOAT
                input_slot: 0,
                aligned_byte_offset: 0,
                input_slot_class: 0,
                instance_data_step_rate: 0,
            },
            D3d11InputElementDesc {
                semantic_name: b"TEXCOORD\0".as_ptr(),
                semantic_index: 0,
                format: 16, // DXGI_FORMAT_R32G32_FLOAT
                input_slot: 0,
                aligned_byte_offset: 8,
                input_slot_class: 0,
                instance_data_step_rate: 0,
            },
        ];
        let hr3 = create_il(d3d11_device, elems.as_ptr(), 2, vs_ptr, vs_len, &mut il);
        com_release(vs_blob);
        com_release(ps_blob);

        if hr1 < 0 || hr2 < 0 || hr3 < 0 {
            com_release(il);
            com_release(ps);
            com_release(vs);
            return None;
        }

        // Dynamic vertex buffer for 4 vertices (triangle strip)
        let create_buf: unsafe extern "system" fn(*mut c_void, *const D3d11BufferDesc, *const D3d11SubresourceData, *mut *mut c_void) -> Hresult =
            std::mem::transmute(*vtbl(d3d11_device).add(3));
        let vb_desc = D3d11BufferDesc {
            byte_width: (std::mem::size_of::<Vertex>() * 4) as u32,
            usage: 2, // D3D11_USAGE_DYNAMIC
            bind_flags: 1, // D3D11_BIND_VERTEX_BUFFER
            cpu_access_flags: 0x10000, // D3D11_CPU_ACCESS_WRITE
            misc_flags: 0,
            structure_byte_stride: 0,
        };
        let mut vb: *mut c_void = null_mut();
        if create_buf(d3d11_device, &vb_desc, null(), &mut vb) < 0 {
            com_release(il);
            com_release(ps);
            com_release(vs);
            return None;
        }

        // Alpha blend state (SRC_ALPHA, INV_SRC_ALPHA)
        let create_blend: unsafe extern "system" fn(*mut c_void, *const D3d11BlendDesc, *mut *mut c_void) -> Hresult =
            std::mem::transmute(*vtbl(d3d11_device).add(20));
        let mut bdesc: D3d11BlendDesc = std::mem::zeroed();
        bdesc.render_target[0] = D3d11RenderTargetBlendDesc {
            blend_enable: 1,
            src_blend: 5, // D3D11_BLEND_SRC_ALPHA
            dest_blend: 6, // D3D11_BLEND_INV_SRC_ALPHA
            blend_op: 1, // ADD
            src_blend_alpha: 2, // ONE
            dest_blend_alpha: 6, // INV_SRC_ALPHA
            blend_op_alpha: 1,
            render_target_write_mask: 0x0F,
        };
        let mut blend_state: *mut c_void = null_mut();
        let _ = create_blend(d3d11_device, &bdesc, &mut blend_state);

        // Rasterizer state (SOLID, CULL_NONE)
        let create_rast: unsafe extern "system" fn(*mut c_void, *const D3d11RasterizerDesc, *mut *mut c_void) -> Hresult =
            std::mem::transmute(*vtbl(d3d11_device).add(22));
        let rdesc = D3d11RasterizerDesc {
            fill_mode: 3, // SOLID
            cull_mode: 1, // NONE
            front_counter_clockwise: 0,
            depth_bias: 0,
            depth_bias_clamp: 0.0,
            slope_scaled_depth_bias: 0.0,
            depth_clip_enable: 0,
            scissor_enable: 0,
            multisample_enable: 0,
            antialiased_line_enable: 0,
        };
        let mut rast_state: *mut c_void = null_mut();
        let _ = create_rast(d3d11_device, &rdesc, &mut rast_state);

        // Point sampler
        let create_samp: unsafe extern "system" fn(*mut c_void, *const D3d11SamplerDesc, *mut *mut c_void) -> Hresult =
            std::mem::transmute(*vtbl(d3d11_device).add(23));
        let sdesc = D3d11SamplerDesc {
            filter: 0, // MIN_MAG_MIP_POINT
            address_u: 3, // CLAMP
            address_v: 3,
            address_w: 3,
            mip_lod_bias: 0.0,
            max_anisotropy: 1,
            comparison_func: 1,
            border_color: [0.0; 4],
            min_lod: 0.0,
            max_lod: f32::MAX,
        };
        let mut sampler: *mut c_void = null_mut();
        let _ = create_samp(d3d11_device, &sdesc, &mut sampler);

        Some(Self {
            d3d11_device,
            d3d11_ctx,
            is_dx12,
            d3d11on12,
            dx12_wrapped: Vec::new(),
            dx12_rtvs: Vec::new(),
            dx11_rtv: null_mut(),
            vs,
            ps,
            input_layout: il,
            vb,
            blend_state,
            rast_state,
            sampler,
            osd_tex: null_mut(),
            osd_srv: null_mut(),
            osd_w: 0,
            osd_h: 0,
            last_seq: 0,
        })
    }

    unsafe fn ensure_osd_texture(&mut self, data: &SharedOsdData) {
        if self.osd_tex.is_null() || self.last_seq != data.seq {
            let bmp = render_osd_bitmap(data);
            self.last_seq = data.seq;

            if self.osd_tex.is_null() || self.osd_w != bmp.width || self.osd_h != bmp.height {
                com_release(self.osd_srv);
                com_release(self.osd_tex);
                self.osd_srv = null_mut();
                self.osd_tex = null_mut();

                let tdesc = D3d11Texture2dDesc {
                    width: bmp.width,
                    height: bmp.height,
                    mip_levels: 1,
                    array_size: 1,
                    format: 87, // DXGI_FORMAT_B8G8R8A8_UNORM
                    sample_desc: DxgiSampleDesc { count: 1, quality: 0 },
                    usage: 0, // D3D11_USAGE_DEFAULT
                    bind_flags: 8, // D3D11_BIND_SHADER_RESOURCE
                    cpu_access_flags: 0,
                    misc_flags: 0,
                };
                let init = D3d11SubresourceData {
                    sys_mem: bmp.pixels.as_ptr() as *const c_void,
                    sys_mem_pitch: bmp.width * 4,
                    sys_mem_slice_pitch: 0,
                };
                let create_tex: unsafe extern "system" fn(*mut c_void, *const D3d11Texture2dDesc, *const D3d11SubresourceData, *mut *mut c_void) -> Hresult =
                    std::mem::transmute(*vtbl(self.d3d11_device).add(5));
                let create_srv: unsafe extern "system" fn(*mut c_void, *mut c_void, *const c_void, *mut *mut c_void) -> Hresult =
                    std::mem::transmute(*vtbl(self.d3d11_device).add(7));

                if create_tex(self.d3d11_device, &tdesc, &init, &mut self.osd_tex) >= 0 {
                    let _ = create_srv(self.d3d11_device, self.osd_tex, null(), &mut self.osd_srv);
                    self.osd_w = bmp.width;
                    self.osd_h = bmp.height;
                }
            } else {
                let update_sub: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *const c_void, *const c_void, u32, u32) =
                    std::mem::transmute(*vtbl(self.d3d11_ctx).add(48));
                update_sub(
                    self.d3d11_ctx,
                    self.osd_tex,
                    0,
                    null(),
                    bmp.pixels.as_ptr() as *const c_void,
                    bmp.width * 4,
                    0,
                );
            }
        }
    }

    unsafe fn draw_onto_rtv(&mut self, rtv: *mut c_void, screen_w: f32, screen_h: f32, data: &SharedOsdData) {
        if rtv.is_null() || self.osd_srv.is_null() || screen_w < 64.0 || screen_h < 64.0 {
            return;
        }

        let w = self.osd_w as f32;
        let h = self.osd_h as f32;
        let ox = data.offset_x.max(0) as f32;
        let oy = data.offset_y.max(0) as f32;

        let (px, py) = match data.position {
            1 => ((screen_w - w) * 0.5, oy),               // TopCenter
            2 => (screen_w - w - ox, oy),                  // TopRight
            3 => (ox, (screen_h - h) * 0.5),               // MiddleLeft
            4 => (screen_w - w - ox, (screen_h - h) * 0.5),// MiddleRight
            5 => (ox, screen_h - h - oy),                  // BottomLeft
            6 => ((screen_w - w) * 0.5, screen_h - h - oy),// BottomCenter
            7 => (screen_w - w - ox, screen_h - h - oy),   // BottomRight
            _ => (ox, oy),                                 // TopLeft
        };

        // Chuyển tọa độ pixel sang NDC [-1, 1]
        let x0 = (px / screen_w) * 2.0 - 1.0;
        let x1 = ((px + w) / screen_w) * 2.0 - 1.0;
        let y0 = 1.0 - (py / screen_h) * 2.0;
        let y1 = 1.0 - ((py + h) / screen_h) * 2.0;

        let verts = [
            Vertex { x: x0, y: y0, u: 0.0, v: 0.0 },
            Vertex { x: x1, y: y0, u: 1.0, v: 0.0 },
            Vertex { x: x0, y: y1, u: 0.0, v: 1.0 },
            Vertex { x: x1, y: y1, u: 1.0, v: 1.0 },
        ];

        // Update vertex buffer
        #[repr(C)]
        struct MappedSub {
            p_data: *mut c_void,
            row_pitch: u32,
            depth_pitch: u32,
        }
        let map_fn: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u32, u32, *mut MappedSub) -> Hresult =
            std::mem::transmute(*vtbl(self.d3d11_ctx).add(14));
        let unmap_fn: unsafe extern "system" fn(*mut c_void, *mut c_void, u32) =
            std::mem::transmute(*vtbl(self.d3d11_ctx).add(15));
        let mut mapped = MappedSub {
            p_data: null_mut(),
            row_pitch: 0,
            depth_pitch: 0,
        };
        if map_fn(self.d3d11_ctx, self.vb, 0, 4 /* WRITE_DISCARD */, 0, &mut mapped) < 0 {
            return;
        }
        std::ptr::copy_nonoverlapping(verts.as_ptr(), mapped.p_data as *mut Vertex, 4);
        unmap_fn(self.d3d11_ctx, self.vb, 0);

        // Save minimal D3D11 state
        let ctx = self.d3d11_ctx;
        let mut old_rtv: *mut c_void = null_mut();
        let mut old_dsv: *mut c_void = null_mut();
        let om_get_rtv: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void, *mut *mut c_void) =
            std::mem::transmute(*vtbl(ctx).add(89));
        om_get_rtv(ctx, 1, &mut old_rtv, &mut old_dsv);

        let mut old_blend: *mut c_void = null_mut();
        let mut old_bf = [0.0f32; 4];
        let mut old_mask = 0u32;
        let om_get_blend: unsafe extern "system" fn(*mut c_void, *mut *mut c_void, *mut f32, *mut u32) =
            std::mem::transmute(*vtbl(ctx).add(91));
        om_get_blend(ctx, &mut old_blend, old_bf.as_mut_ptr(), &mut old_mask);

        let mut old_rs: *mut c_void = null_mut();
        let rs_get_state: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) =
            std::mem::transmute(*vtbl(ctx).add(94));
        rs_get_state(ctx, &mut old_rs);

        let mut num_vps = 1u32;
        let mut old_vp: D3d11Viewport = std::mem::zeroed();
        let rs_get_vps: unsafe extern "system" fn(*mut c_void, *mut u32, *mut D3d11Viewport) =
            std::mem::transmute(*vtbl(ctx).add(95));
        rs_get_vps(ctx, &mut num_vps, &mut old_vp);

        let mut old_il: *mut c_void = null_mut();
        let ia_get_il: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) =
            std::mem::transmute(*vtbl(ctx).add(78));
        ia_get_il(ctx, &mut old_il);

        let mut old_topo = 0u32;
        let ia_get_topo: unsafe extern "system" fn(*mut c_void, *mut u32) =
            std::mem::transmute(*vtbl(ctx).add(83));
        ia_get_topo(ctx, &mut old_topo);

        let mut old_vs: *mut c_void = null_mut();
        let mut old_ps: *mut c_void = null_mut();
        let vs_get: unsafe extern "system" fn(*mut c_void, *mut *mut c_void, *mut *mut c_void, *mut u32) =
            std::mem::transmute(*vtbl(ctx).add(76));
        let ps_get: unsafe extern "system" fn(*mut c_void, *mut *mut c_void, *mut *mut c_void, *mut u32) =
            std::mem::transmute(*vtbl(ctx).add(74));
        let mut cnt0 = 0u32;
        let mut cnt1 = 0u32;
        vs_get(ctx, &mut old_vs, null_mut(), &mut cnt0);
        ps_get(ctx, &mut old_ps, null_mut(), &mut cnt1);

        // Set our state
        let om_set_rtv: unsafe extern "system" fn(*mut c_void, u32, *const *mut c_void, *mut c_void) =
            std::mem::transmute(*vtbl(ctx).add(33));
        let om_set_blend: unsafe extern "system" fn(*mut c_void, *mut c_void, *const f32, u32) =
            std::mem::transmute(*vtbl(ctx).add(35));
        let rs_set_state: unsafe extern "system" fn(*mut c_void, *mut c_void) =
            std::mem::transmute(*vtbl(ctx).add(43));
        let rs_set_vps: unsafe extern "system" fn(*mut c_void, u32, *const D3d11Viewport) =
            std::mem::transmute(*vtbl(ctx).add(44));
        let ia_set_il: unsafe extern "system" fn(*mut c_void, *mut c_void) =
            std::mem::transmute(*vtbl(ctx).add(17));
        let ia_set_vb: unsafe extern "system" fn(*mut c_void, u32, u32, *const *mut c_void, *const u32, *const u32) =
            std::mem::transmute(*vtbl(ctx).add(18));
        let ia_set_topo: unsafe extern "system" fn(*mut c_void, u32) =
            std::mem::transmute(*vtbl(ctx).add(24));
        let vs_set: unsafe extern "system" fn(*mut c_void, *mut c_void, *const *mut c_void, u32) =
            std::mem::transmute(*vtbl(ctx).add(11));
        let ps_set: unsafe extern "system" fn(*mut c_void, *mut c_void, *const *mut c_void, u32) =
            std::mem::transmute(*vtbl(ctx).add(9));
        let ps_set_srv: unsafe extern "system" fn(*mut c_void, u32, u32, *const *mut c_void) =
            std::mem::transmute(*vtbl(ctx).add(8));
        let ps_set_samp: unsafe extern "system" fn(*mut c_void, u32, u32, *const *mut c_void) =
            std::mem::transmute(*vtbl(ctx).add(10));
        let draw: unsafe extern "system" fn(*mut c_void, u32, u32) =
            std::mem::transmute(*vtbl(ctx).add(13));

        let vp = D3d11Viewport {
            top_left_x: 0.0,
            top_left_y: 0.0,
            width: screen_w,
            height: screen_h,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let stride = std::mem::size_of::<Vertex>() as u32;
        let offset = 0u32;

        om_set_rtv(ctx, 1, &rtv, null_mut());
        om_set_blend(ctx, self.blend_state, null(), 0xFFFF_FFFF);
        rs_set_state(ctx, self.rast_state);
        rs_set_vps(ctx, 1, &vp);
        ia_set_il(ctx, self.input_layout);
        ia_set_vb(ctx, 0, 1, &self.vb, &stride, &offset);
        ia_set_topo(ctx, 5 /* TRIANGLESTRIP */);
        vs_set(ctx, self.vs, null(), 0);
        ps_set(ctx, self.ps, null(), 0);
        ps_set_srv(ctx, 0, 1, &self.osd_srv);
        ps_set_samp(ctx, 0, 1, &self.sampler);
        draw(ctx, 4, 0);

        // Restore state
        om_set_rtv(ctx, 1, &old_rtv, old_dsv);
        om_set_blend(ctx, old_blend, old_bf.as_ptr(), old_mask);
        rs_set_state(ctx, old_rs);
        if num_vps > 0 {
            rs_set_vps(ctx, num_vps, &old_vp);
        }
        ia_set_il(ctx, old_il);
        ia_set_topo(ctx, old_topo);
        vs_set(ctx, old_vs, null(), 0);
        ps_set(ctx, old_ps, null(), 0);

        com_release(old_rtv);
        com_release(old_dsv);
        com_release(old_blend);
        com_release(old_rs);
        com_release(old_il);
        com_release(old_vs);
        com_release(old_ps);
    }
}

// ============================================================================
// Hooked Functions: Present, ResizeBuffers, ExecuteCommandLists
// ============================================================================

unsafe extern "system" fn hook_execute_command_lists(
    queue: *mut c_void,
    num_lists: u32,
    lists: *const *mut c_void,
) {
    if !queue.is_null() && LAST_D3D12_QUEUE.load(Ordering::Relaxed) == 0 {
        let get_desc: unsafe extern "system" fn(*mut c_void, *mut D3d12CommandQueueDesc) =
            std::mem::transmute(*vtbl(queue).add(18));
        let mut desc: D3d12CommandQueueDesc = std::mem::zeroed();
        get_desc(queue, &mut desc);
        if desc.queue_type == 0 /* D3D12_COMMAND_LIST_TYPE_DIRECT */ {
            LAST_D3D12_QUEUE.store(queue as usize, Ordering::Release);
        }
    }
    let orig = ORIG_EXEC_CMD_LISTS.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "system" fn(*mut c_void, u32, *const *mut c_void) =
            std::mem::transmute(orig);
        f(queue, num_lists, lists);
    }
}

unsafe extern "system" fn hook_resize_buffers(
    swap_chain: *mut c_void,
    buffer_count: u32,
    width: u32,
    height: u32,
    new_format: u32,
    swap_chain_flags: u32,
) -> Hresult {
    if let Ok(mut guard) = RENDERER.lock() {
        if let Some(r) = guard.as_mut() {
            r.release_targets();
        }
    }
    let orig = ORIG_RESIZE_BUFFERS.load(Ordering::Acquire);
    let f: unsafe extern "system" fn(*mut c_void, u32, u32, u32, u32, u32) -> Hresult =
        std::mem::transmute(orig);
    f(
        swap_chain,
        buffer_count,
        width,
        height,
        new_format,
        swap_chain_flags,
    )
}

unsafe extern "system" fn hook_present(
    swap_chain: *mut c_void,
    sync_interval: u32,
    flags: u32,
) -> Hresult {
    if IN_PRESENT
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_ok()
    {
        if let Some(data) = get_shared_data() {
            if data.enabled != 0 {
                render_frame_overlay(swap_chain, data);
            }
        }
        IN_PRESENT.store(false, Ordering::Release);
    }

    let orig = ORIG_PRESENT.load(Ordering::Acquire);
    let f: unsafe extern "system" fn(*mut c_void, u32, u32) -> Hresult = std::mem::transmute(orig);
    f(swap_chain, sync_interval, flags)
}

unsafe fn render_frame_overlay(swap_chain: *mut c_void, data: &SharedOsdData) {
    let Ok(mut guard) = RENDERER.lock() else {
        return;
    };

    let get_desc: unsafe extern "system" fn(*mut c_void, *mut DxgiSwapChainDesc) -> Hresult =
        std::mem::transmute(*vtbl(swap_chain).add(12));
    let mut sc_desc: DxgiSwapChainDesc = std::mem::zeroed();
    if get_desc(swap_chain, &mut sc_desc) < 0 {
        return;
    }
    let screen_w = sc_desc.buffer_desc.width as f32;
    let screen_h = sc_desc.buffer_desc.height as f32;

    if guard.is_none() {
        let get_device: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hresult =
            std::mem::transmute(*vtbl(swap_chain).add(7));

        let mut d3d11_dev: *mut c_void = null_mut();
        if get_device(swap_chain, &IID_ID3D11DEVICE, &mut d3d11_dev) >= 0 && !d3d11_dev.is_null() {
            let get_ctx: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) =
                std::mem::transmute(*vtbl(d3d11_dev).add(40));
            let mut d3d11_ctx: *mut c_void = null_mut();
            get_ctx(d3d11_dev, &mut d3d11_ctx);
            if !d3d11_ctx.is_null() {
                if let Some(r) = OverlayRenderer::init_pipeline(d3d11_dev, d3d11_ctx, false, null_mut()) {
                    *guard = Some(r);
                } else {
                    com_release(d3d11_ctx);
                    com_release(d3d11_dev);
                }
            } else {
                com_release(d3d11_dev);
            }
        } else {
            // Thử DX12 qua D3D11On12
            let mut d3d12_dev: *mut c_void = null_mut();
            let queue = LAST_D3D12_QUEUE.load(Ordering::Acquire) as *mut c_void;
            if !queue.is_null()
                && get_device(swap_chain, &IID_ID3D12DEVICE, &mut d3d12_dev) >= 0
                && !d3d12_dev.is_null()
            {
                let d3d11_mod = GetModuleHandleW(to_wide("d3d11.dll").as_ptr());
                if !d3d11_mod.is_null() {
                    let proc = GetProcAddress(d3d11_mod, b"D3D11On12CreateDevice\0".as_ptr());
                    if !proc.is_null() {
                        type Fn11On12 = unsafe extern "system" fn(
                            *mut c_void,
                            u32,
                            *const u32,
                            u32,
                            *const *mut c_void,
                            u32,
                            u32,
                            *mut *mut c_void,
                            *mut *mut c_void,
                            *mut u32,
                        ) -> Hresult;
                        let create_11on12: Fn11On12 = std::mem::transmute(proc);
                        let mut dev11: *mut c_void = null_mut();
                        let mut ctx11: *mut c_void = null_mut();
                        if create_11on12(
                            d3d12_dev,
                            0,
                            null(),
                            0,
                            &queue,
                            1,
                            0,
                            &mut dev11,
                            &mut ctx11,
                            null_mut(),
                        ) >= 0
                            && !dev11.is_null()
                        {
                            let mut dev11on12: *mut c_void = null_mut();
                            if com_query(dev11, &IID_ID3D11ON12DEVICE, &mut dev11on12) >= 0
                                && !dev11on12.is_null()
                            {
                                if let Some(r) =
                                    OverlayRenderer::init_pipeline(dev11, ctx11, true, dev11on12)
                                {
                                    *guard = Some(r);
                                } else {
                                    com_release(dev11on12);
                                    com_release(ctx11);
                                    com_release(dev11);
                                }
                            } else {
                                com_release(ctx11);
                                com_release(dev11);
                            }
                        }
                    }
                }
                com_release(d3d12_dev);
            }
        }
    }

    let Some(r) = guard.as_mut() else {
        return;
    };

    r.ensure_osd_texture(data);

    let get_buffer: unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> Hresult =
        std::mem::transmute(*vtbl(swap_chain).add(9));
    let create_rtv: unsafe extern "system" fn(*mut c_void, *mut c_void, *const c_void, *mut *mut c_void) -> Hresult =
        std::mem::transmute(*vtbl(r.d3d11_device).add(9));

    if !r.is_dx12 {
        if r.dx11_rtv.is_null() {
            let mut back_buf: *mut c_void = null_mut();
            if get_buffer(swap_chain, 0, &IID_ID3D11TEXTURE2D, &mut back_buf) >= 0
                && !back_buf.is_null()
            {
                let _ = create_rtv(r.d3d11_device, back_buf, null(), &mut r.dx11_rtv);
                com_release(back_buf);
            }
        }
        r.draw_onto_rtv(r.dx11_rtv, screen_w, screen_h, data);
    } else {
        let buf_count = sc_desc.buffer_count.clamp(1, 8) as usize;
        if r.dx12_wrapped.is_empty() {
            let wrap_fn: unsafe extern "system" fn(*mut c_void, *mut c_void, *const D3d11ResourceFlags, u32, u32, *const Guid, *mut *mut c_void) -> Hresult =
                std::mem::transmute(*vtbl(r.d3d11on12).add(3));
            let flags = D3d11ResourceFlags {
                bind_flags: 0x20, // D3D11_BIND_RENDER_TARGET
                misc_flags: 0,
                cpu_access_flags: 0,
                structure_byte_stride: 0,
            };
            for i in 0..buf_count {
                let mut res12: *mut c_void = null_mut();
                if get_buffer(swap_chain, i as u32, &IID_ID3D12RESOURCE, &mut res12) >= 0
                    && !res12.is_null()
                {
                    let mut wrapped: *mut c_void = null_mut();
                    let _ = wrap_fn(
                        r.d3d11on12,
                        res12,
                        &flags,
                        0, // D3D12_RESOURCE_STATE_COMMON / PRESENT
                        0,
                        &IID_ID3D11RESOURCE,
                        &mut wrapped,
                    );
                    com_release(res12);
                    let mut rtv: *mut c_void = null_mut();
                    if !wrapped.is_null() {
                        let _ = create_rtv(r.d3d11_device, wrapped, null(), &mut rtv);
                    }
                    r.dx12_wrapped.push(wrapped);
                    r.dx12_rtvs.push(rtv);
                }
            }
        }

        let mut sc3: *mut c_void = null_mut();
        if com_query(swap_chain, &IID_IDXGISWAPCHAIN3, &mut sc3) >= 0 && !sc3.is_null() {
            let get_idx: unsafe extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(*vtbl(sc3).add(36));
            let idx = get_idx(sc3) as usize;
            com_release(sc3);

            if let (Some(&wrapped), Some(&rtv)) = (r.dx12_wrapped.get(idx), r.dx12_rtvs.get(idx)) {
                if !wrapped.is_null() && !rtv.is_null() {
                    let acquire: unsafe extern "system" fn(*mut c_void, *const *mut c_void, u32) =
                        std::mem::transmute(*vtbl(r.d3d11on12).add(5));
                    let release: unsafe extern "system" fn(*mut c_void, *const *mut c_void, u32) =
                        std::mem::transmute(*vtbl(r.d3d11on12).add(4));
                    let flush: unsafe extern "system" fn(*mut c_void) =
                        std::mem::transmute(*vtbl(r.d3d11_ctx).add(111));

                    acquire(r.d3d11on12, &wrapped, 1);
                    r.draw_onto_rtv(rtv, screen_w, screen_h, data);
                    release(r.d3d11on12, &wrapped, 1);
                    flush(r.d3d11_ctx);
                }
            }
        }
    }
}

// ============================================================================
// Vtable Patching & DllMain
// ============================================================================

unsafe fn patch_vtable_slot(vtable: *mut usize, index: usize, new_fn: usize) -> Option<usize> {
    let slot = vtable.add(index);
    let mut old_prot = 0u32;
    if VirtualProtect(
        slot as *mut c_void,
        std::mem::size_of::<usize>(),
        0x40, // PAGE_EXECUTE_READWRITE
        &mut old_prot,
    ) == 0
    {
        return None;
    }
    let orig = *slot;
    *slot = new_fn;
    let mut dummy = 0u32;
    VirtualProtect(slot as *mut c_void, std::mem::size_of::<usize>(), old_prot, &mut dummy);
    Some(orig)
}

unsafe fn install_hooks() {
    // Đợi game nạp d3d11.dll hoặc d3d12.dll (tối đa 5 giây).
    for _ in 0..50 {
        let has_11 = !GetModuleHandleW(to_wide("d3d11.dll").as_ptr()).is_null();
        let has_12 = !GetModuleHandleW(to_wide("d3d12.dll").as_ptr()).is_null();
        if has_11 || has_12 {
            break;
        }
        Sleep(100);
    }

    let h_inst = MODULE_HANDLE.load(Ordering::Acquire) as Hmodule;
    let cls = to_wide("SysPulseHookDummyCls");
    let wc = WndClassExW {
        cb_size: std::mem::size_of::<WndClassExW>() as u32,
        style: 0,
        lpfn_wnd_proc: Some(DefWindowProcW),
        cb_cls_extra: 0,
        cb_wnd_extra: 0,
        h_instance: h_inst,
        h_icon: null_mut(),
        h_cursor: null_mut(),
        hbr_background: null_mut(),
        lpsz_menu_name: null(),
        lpsz_class_name: cls.as_ptr(),
        h_icon_sm: null_mut(),
    };
    RegisterClassExW(&wc);
    let hwnd = CreateWindowExW(
        0,
        cls.as_ptr(),
        cls.as_ptr(),
        0,
        0,
        0,
        64,
        64,
        null_mut(),
        null_mut(),
        h_inst,
        null_mut(),
    );

    if !hwnd.is_null() {
        let mut d3d11_mod = GetModuleHandleW(to_wide("d3d11.dll").as_ptr());
        if d3d11_mod.is_null() {
            d3d11_mod = LoadLibraryW(to_wide("d3d11.dll").as_ptr());
        }
        if !d3d11_mod.is_null() {
            let proc = GetProcAddress(d3d11_mod, b"D3D11CreateDeviceAndSwapChain\0".as_ptr());
            if !proc.is_null() {
                type FnCreate = unsafe extern "system" fn(
                    *mut c_void,
                    u32,
                    Hmodule,
                    u32,
                    *const u32,
                    u32,
                    u32,
                    *const DxgiSwapChainDesc,
                    *mut *mut c_void,
                    *mut *mut c_void,
                    *mut u32,
                    *mut *mut c_void,
                ) -> Hresult;
                let create_fn: FnCreate = std::mem::transmute(proc);
                let desc = DxgiSwapChainDesc {
                    buffer_desc: DxgiModeDesc {
                        width: 64,
                        height: 64,
                        refresh_num: 60,
                        refresh_den: 1,
                        format: 28, // R8G8B8A8_UNORM
                        scanline_ordering: 0,
                        scaling: 0,
                    },
                    sample_desc: DxgiSampleDesc { count: 1, quality: 0 },
                    buffer_usage: 0x20,
                    buffer_count: 1,
                    output_window: hwnd,
                    windowed: 1,
                    swap_effect: 0,
                    flags: 0,
                };
                let mut sc: *mut c_void = null_mut();
                let mut dev: *mut c_void = null_mut();
                let mut ctx: *mut c_void = null_mut();
                let levels = [0xB000u32, 0xA100u32];
                if create_fn(
                    null_mut(),
                    1, // HARDWARE
                    null_mut(),
                    0,
                    levels.as_ptr(),
                    2,
                    7, // D3D11_SDK_VERSION
                    &desc,
                    &mut sc,
                    &mut dev,
                    null_mut(),
                    &mut ctx,
                ) >= 0
                    && !sc.is_null()
                {
                    let sc_vtbl = vtbl(sc);
                    SWAPCHAIN_VTABLE.store(sc_vtbl as usize, Ordering::Release);
                    if let Some(orig) =
                        patch_vtable_slot(sc_vtbl, 8, hook_present as *const () as usize)
                    {
                        ORIG_PRESENT.store(orig, Ordering::Release);
                    }
                    if let Some(orig) =
                        patch_vtable_slot(sc_vtbl, 13, hook_resize_buffers as *const () as usize)
                    {
                        ORIG_RESIZE_BUFFERS.store(orig, Ordering::Release);
                    }
                    com_release(ctx);
                    com_release(dev);
                    com_release(sc);
                }
            }
        }
        DestroyWindow(hwnd);
    }
    UnregisterClassW(cls.as_ptr(), h_inst);

    // Nếu game có nạp d3d12.dll, hook thêm ExecuteCommandLists để bắt Direct CommandQueue.
    let d3d12_mod = GetModuleHandleW(to_wide("d3d12.dll").as_ptr());
    if !d3d12_mod.is_null() {
        let proc = GetProcAddress(d3d12_mod, b"D3D12CreateDevice\0".as_ptr());
        if !proc.is_null() {
            type FnCreate12 =
                unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> Hresult;
            let create12: FnCreate12 = std::mem::transmute(proc);
            let mut dev12: *mut c_void = null_mut();
            if create12(null_mut(), 0xB000, &IID_ID3D12DEVICE, &mut dev12) >= 0 && !dev12.is_null()
            {
                let create_q: unsafe extern "system" fn(*mut c_void, *const D3d12CommandQueueDesc, *const Guid, *mut *mut c_void) -> Hresult =
                    std::mem::transmute(*vtbl(dev12).add(8));
                let iid_q = Guid {
                    data1: 0x0EC8_70A6,
                    data2: 0x5D7E,
                    data3: 0x4C22,
                    data4: [0x8C, 0xFC, 0x5B, 0xAA, 0xE0, 0x76, 0x16, 0xED],
                };
                let qdesc = D3d12CommandQueueDesc {
                    queue_type: 0,
                    priority: 0,
                    flags: 0,
                    node_mask: 0,
                };
                let mut q: *mut c_void = null_mut();
                if create_q(dev12, &qdesc, &iid_q, &mut q) >= 0 && !q.is_null() {
                    let q_vtbl = vtbl(q);
                    CMD_QUEUE_VTABLE.store(q_vtbl as usize, Ordering::Release);
                    if let Some(orig) = patch_vtable_slot(
                        q_vtbl,
                        10,
                        hook_execute_command_lists as *const () as usize,
                    ) {
                        ORIG_EXEC_CMD_LISTS.store(orig, Ordering::Release);
                    }
                    com_release(q);
                }
                com_release(dev12);
            }
        }
    }
}

unsafe fn uninstall_hooks() {
    let sc_vtbl = SWAPCHAIN_VTABLE.load(Ordering::Acquire) as *mut usize;
    let orig_p = ORIG_PRESENT.load(Ordering::Acquire);
    let orig_r = ORIG_RESIZE_BUFFERS.load(Ordering::Acquire);
    if !sc_vtbl.is_null() && orig_p != 0 {
        let _ = patch_vtable_slot(sc_vtbl, 8, orig_p);
    }
    if !sc_vtbl.is_null() && orig_r != 0 {
        let _ = patch_vtable_slot(sc_vtbl, 13, orig_r);
    }

    let q_vtbl = CMD_QUEUE_VTABLE.load(Ordering::Acquire) as *mut usize;
    let orig_q = ORIG_EXEC_CMD_LISTS.load(Ordering::Acquire);
    if !q_vtbl.is_null() && orig_q != 0 {
        let _ = patch_vtable_slot(q_vtbl, 10, orig_q);
    }

    if let Ok(mut guard) = RENDERER.lock() {
        if let Some(mut r) = guard.take() {
            r.release_all();
        }
    }

    let view = SHARED_VIEW.swap(0, Ordering::AcqRel);
    if view != 0 {
        UnmapViewOfFile(view as *const c_void);
    }
    let h = SHARED_HANDLE.swap(0, Ordering::AcqRel);
    if h != 0 {
        CloseHandle(h as Handle);
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllMain(
    h_module: Hmodule,
    reason: u32,
    _reserved: *mut c_void,
) -> Bool {
    const DLL_PROCESS_ATTACH: u32 = 1;
    const DLL_PROCESS_DETACH: u32 = 0;

    if reason == DLL_PROCESS_ATTACH {
        MODULE_HANDLE.store(h_module as usize, Ordering::Release);
        DisableThreadLibraryCalls(h_module);
        let _ = thread::spawn(|| {
            install_hooks();
        });
    } else if reason == DLL_PROCESS_DETACH {
        uninstall_hooks();
    }
    1
}
