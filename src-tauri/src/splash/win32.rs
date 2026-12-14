//! The starting window on Windows: a borderless window on a thread of its own with its own message
//! loop and a timer, showing the scene's pixels. Text comes from GDI as coverage masks.

use super::paint::Mask;
use super::scene::{Font, Guarded, Typesetter, HEIGHT, WIDTH, ZOOM};
use super::TITLE;
use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Instant;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, EndPaint,
    GdiFlush, GetTextExtentPoint32W, InvalidateRect, SelectObject, SetBkMode, SetDIBitsToDevice,
    SetTextColor, TextOutW, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DIB_RGB_COLORS, FF_ROMAN, FF_SWISS, HDC, HFONT, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
    TRANSPARENT, VARIABLE_PITCH,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, IsIconic, KillTimer,
    LoadIconW, PostMessageW, PostQuitMessage, RegisterClassExW, SetForegroundWindow, SetTimer, ShowWindow,
    SystemParametersInfoW, TranslateMessage, CS_DROPSHADOW, HTCAPTION, MSG, SPI_GETCLIENTAREAANIMATION,
    SPI_GETWORKAREA, SW_RESTORE, SW_SHOWNORMAL, WM_APP, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_NCHITTEST,
    WM_PAINT, WM_TIMER, WNDCLASSEXW, WS_EX_APPWINDOW, WS_POPUP,
};

/// The window handle: 0 before it exists, CLOSED once closing was asked for.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
const CLOSED: isize = -1;
const WM_SPLASH_CLOSE: u32 = WM_APP + 1;
const TIMER: usize = 1;

thread_local! {
    static PAINTER: RefCell<Option<Painter>> = const { RefCell::new(None) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// GDI fonts and a memory device context for setting text into masks.
pub(crate) struct GdiText {
    dc: HDC,
    message: HFONT,
    note: HFONT,
    number: HFONT,
    result: HFONT,
}

impl GdiText {
    /// # Safety
    /// Call on the thread that uses the result.
    pub(crate) unsafe fn new(scale: f32) -> Self {
        let font = |px: f32, weight: i32, family: u32, face: &str| {
            let face = wide(face);
            CreateFontW(
                -((px * scale).round() as i32),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                ANTIALIASED_QUALITY as u32,
                (VARIABLE_PITCH as u32) | family,
                face.as_ptr(),
            )
        };
        Self {
            dc: CreateCompatibleDC(std::ptr::null_mut()),
            // The app's serif (--font-serif) and sans (--font-sans) faces.
            message: font(22.0, 400, FF_ROMAN as u32, "Georgia"),
            note: font(12.5, 400, FF_SWISS as u32, "Segoe UI"),
            number: font(13.0, 700, FF_SWISS as u32, "Segoe UI"),
            result: font(24.0, 800, FF_SWISS as u32, "Segoe UI"),
        }
    }
}

impl Typesetter for GdiText {
    fn mask(&mut self, text: &str, font: Font) -> Mask {
        let empty = Mask { width: 0, height: 0, coverage: Vec::new() };
        let font = match font {
            Font::Message => self.message,
            Font::Note => self.note,
            Font::Number => self.number,
            Font::Result => self.result,
        };
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            if self.dc.is_null() || font.is_null() {
                return empty;
            }
            let previous_font = SelectObject(self.dc, font);
            let mut size: SIZE = std::mem::zeroed();
            GetTextExtentPoint32W(self.dc, text.as_ptr(), text.len() as i32, &mut size);
            let (width, height) = ((size.cx + 6).max(1) as usize, (size.cy + 2).max(1) as usize);
            let info = bitmap_info(width, height);
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(self.dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                SelectObject(self.dc, previous_font);
                return empty;
            }
            let previous_bitmap = SelectObject(self.dc, bitmap);
            let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), width * height);
            pixels.fill(0);
            SetBkMode(self.dc, TRANSPARENT as _);
            SetTextColor(self.dc, 0x00ff_ffff);
            TextOutW(self.dc, 3, 1, text.as_ptr(), text.len() as i32);
            GdiFlush();
            let coverage = pixels.iter().map(|p| ((p >> 8) & 0xff) as u8).collect();
            SelectObject(self.dc, previous_bitmap);
            SelectObject(self.dc, previous_font);
            DeleteObject(bitmap);
            Mask { width, height, coverage }
        }
    }
}

impl Drop for GdiText {
    fn drop(&mut self) {
        unsafe {
            for font in [self.message, self.note, self.number, self.result] {
                if !font.is_null() {
                    DeleteObject(font);
                }
            }
            if !self.dc.is_null() {
                DeleteDC(self.dc);
            }
        }
    }
}

fn bitmap_info(width: usize, height: usize) -> BITMAPINFO {
    let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width as i32,
        // Negative: rows top to bottom, as the scene keeps them.
        biHeight: -(height as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..unsafe { std::mem::zeroed() }
    };
    info
}

/// The window's frames: the scene (behind its guard) and the text it needs. The window paints
/// these, and the stand-alone preview records exactly these.
pub(crate) struct Frames {
    scene: Guarded,
    text: GdiText,
}

impl Frames {
    /// `scale` is the display's scaling (1 at 100%); the scene is drawn `ZOOM` times larger.
    ///
    /// # Safety
    /// Call on the thread that uses the result.
    pub(crate) unsafe fn new(scale: f32, first_start: bool, seed: u64) -> Self {
        let scale = scale * ZOOM;
        let mut text = GdiText::new(scale);
        let (width, height) = ((WIDTH * scale).round() as usize, (HEIGHT * scale).round() as usize);
        let scene = Guarded::new(width, height, scale, first_start, seed, &mut text);
        Self { scene, text }
    }

    pub(crate) fn size(&self) -> (usize, usize) {
        (self.scene.width(), self.scene.height())
    }

    /// The pixels (0x00RRGGBB, rows top to bottom) `t` seconds after the window opened.
    pub(crate) fn frame(&mut self, t: f64, motion: bool) -> &[u32] {
        self.scene.render(t, motion, &mut self.text)
    }
}

/// Whether the player lets Windows animate ("Animation effects" in Accessibility settings).
pub(crate) fn motion_allowed() -> bool {
    let mut enabled: i32 = 1;
    let ok =
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut enabled as *mut i32).cast(), 0) };
    ok == 0 || enabled != 0
}

struct Painter {
    frames: Frames,
    start: Instant,
    motion: bool,
}

pub(crate) fn show(first_start: bool) {
    let _ = std::thread::Builder::new()
        .name("sylvia-gm-starting-window".into())
        .spawn(move || unsafe { run(first_start) });
}

pub(crate) fn close() {
    let window = WINDOW.swap(CLOSED, Ordering::AcqRel);
    if window > 0 {
        unsafe { PostMessageW(window as HWND, WM_SPLASH_CLOSE, 0, 0) };
    }
}

pub(crate) fn focus() {
    let window = WINDOW.load(Ordering::Acquire);
    if window > 0 {
        unsafe {
            if IsIconic(window as HWND) != 0 {
                ShowWindow(window as HWND, SW_RESTORE);
            }
            SetForegroundWindow(window as HWND);
        }
    }
}

unsafe fn run(first_start: bool) {
    let instance = GetModuleHandleW(std::ptr::null());
    let class = wide("SylviaGMStarting");
    // The program's icon: tauri-build embeds it as 32512; Sylvia's resource.rc also as 1.
    let mut icon = LoadIconW(instance, 32512 as _);
    if icon.is_null() {
        icon = LoadIconW(instance, 1 as _);
    }
    let registration = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_DROPSHADOW,
        lpfnWndProc: Some(procedure),
        hInstance: instance,
        hIcon: icon,
        hIconSm: icon,
        lpszClassName: class.as_ptr(),
        ..std::mem::zeroed()
    };
    RegisterClassExW(&registration);

    let scale = GetDpiForSystem().max(96) as f32 / 96.0;
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x5eed);
    let motion = motion_allowed();
    let frames = Frames::new(scale, first_start, seed);
    let (width, height) = frames.size();
    let (width, height) = (width as i32, height as i32);
    let mut area: RECT = std::mem::zeroed();
    let (x, y) = if SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut area as *mut RECT).cast(), 0) != 0 {
        (area.left + (area.right - area.left - width) / 2, area.top + (area.bottom - area.top - height) / 2)
    } else {
        (100, 100)
    };
    let title = wide(TITLE);
    // No caption and no close button; its own taskbar button, with the title tools look for.
    let window = CreateWindowExW(
        WS_EX_APPWINDOW,
        class.as_ptr(),
        title.as_ptr(),
        WS_POPUP,
        x,
        y,
        width,
        height,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        instance,
        std::ptr::null(),
    );
    if window.is_null() {
        return;
    }
    // Rounded corners where Windows draws them (Windows 11); ignored elsewhere.
    let round = DWMWCP_ROUND;
    DwmSetWindowAttribute(
        window,
        DWMWA_WINDOW_CORNER_PREFERENCE as u32,
        (&round as *const i32).cast(),
        std::mem::size_of::<i32>() as u32,
    );
    PAINTER.with(|slot| *slot.borrow_mut() = Some(Painter { frames, start: Instant::now(), motion }));
    if WINDOW.compare_exchange(0, window as isize, Ordering::AcqRel, Ordering::Acquire).is_err() {
        // Start-up finished before the window existed.
        DestroyWindow(window);
    } else {
        ShowWindow(window, SW_SHOWNORMAL);
        // About 30 frames a second while moving; with reduced motion, often enough to change
        // the message on time.
        SetTimer(window, TIMER, if motion { 33 } else { 250 }, None);
    }
    let mut message: MSG = std::mem::zeroed();
    while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
        TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    PAINTER.with(|slot| slot.borrow_mut().take());
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_PAINT => {
            paint(window);
            0
        }
        WM_TIMER => {
            InvalidateRect(window, std::ptr::null(), 0);
            0
        }
        WM_ERASEBKGND => 1,
        // Dragging anywhere moves it, as a caption would.
        WM_NCHITTEST => HTCAPTION as LRESULT,
        // The player can't close it; it closes when the main window opens.
        WM_CLOSE => 0,
        WM_SPLASH_CLOSE => {
            DestroyWindow(window);
            0
        }
        WM_DESTROY => {
            KillTimer(window, TIMER);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(window, message, wparam, lparam),
    }
}

unsafe fn paint(window: HWND) {
    let mut paint: PAINTSTRUCT = std::mem::zeroed();
    let context = BeginPaint(window, &mut paint);
    PAINTER.with(|slot| {
        if let Some(painter) = slot.borrow_mut().as_mut() {
            let t = painter.start.elapsed().as_secs_f64();
            let motion = painter.motion;
            let (width, height) = painter.frames.size();
            let pixels = painter.frames.frame(t, motion);
            if pixels.len() != width * height {
                return;
            }
            let info = bitmap_info(width, height);
            SetDIBitsToDevice(
                context,
                0,
                0,
                width as u32,
                height as u32,
                0,
                0,
                0,
                height as u32,
                pixels.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
            );
        }
    });
    EndPaint(window, &paint);
}
