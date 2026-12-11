//! The "Starting Sylvia…" window, shown from the first moment until the main window's page has
//! loaded.
//!
//! It is a native window, not a web view: on a slow first start the web view itself can take
//! minutes to set up, and this window has to appear before that. On Windows it runs on a thread
//! of its own with its own message loop; on Linux it is a GTK window on the main thread. The
//! player can't close it: it closes when the main window opens, or when start-up fails and
//! Sylvia says why.

use tauri::AppHandle;

// Not "Sylvia GM": that title is the main window's, which tools and checks look for.
const TITLE: &str = "Sylvia GM - starting";
const HEADLINE: &str = "Starting Sylvia\u{2026}";
const NOTE: &str = "The first start on a computer can take a few minutes.";

/// Shows the window. Call once, from the main thread.
pub(crate) fn show(app: &AppHandle) {
    let _ = app;
    #[cfg(windows)]
    windows::show();
    #[cfg(target_os = "linux")]
    linux::show();
}

/// Closes the window if it is open. Any thread; repeated calls do nothing.
pub(crate) fn close(app: &AppHandle) {
    let _ = app;
    #[cfg(windows)]
    windows::close();
    #[cfg(target_os = "linux")]
    let _ = app.run_on_main_thread(linux::close);
}

/// Brings the window forward if it is open (a second start of an installed copy). Any thread.
pub(crate) fn focus(app: &AppHandle) {
    let _ = app;
    #[cfg(windows)]
    windows::focus();
    #[cfg(target_os = "linux")]
    let _ = app.run_on_main_thread(linux::focus);
}

#[cfg(windows)]
mod windows {
    use super::{HEADLINE, NOTE, TITLE};
    use std::sync::atomic::{AtomicIsize, Ordering};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, CreateFontIndirectW, DeleteObject, DrawTextW, EndPaint, FillRect, GetSysColor,
        GetSysColorBrush, SelectObject, SetBkMode, SetTextColor, COLOR_WINDOW, COLOR_WINDOWTEXT, DT_CENTER,
        DT_NOPREFIX, DT_WORDBREAK, HFONT, PAINTSTRUCT, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
        IsIconic, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassExW, SetForegroundWindow,
        ShowWindow, SystemParametersInfoW, TranslateMessage, MSG, NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS,
        SPI_GETWORKAREA, SW_RESTORE, WM_APP, WM_CLOSE, WM_DESTROY, WM_PAINT, WNDCLASSEXW, WS_CAPTION,
        WS_VISIBLE,
    };

    /// The window handle: 0 before it exists, CLOSED once closing was asked for.
    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    const CLOSED: isize = -1;
    const WM_SPLASH_CLOSE: u32 = WM_APP + 1;

    /// Fonts for painting, made on the window's thread.
    static HEADLINE_FONT: AtomicIsize = AtomicIsize::new(0);
    static NOTE_FONT: AtomicIsize = AtomicIsize::new(0);

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub(super) fn show() {
        let _ =
            std::thread::Builder::new().name("sylvia-gm-starting-window".into()).spawn(|| unsafe { run() });
    }

    pub(super) fn close() {
        let window = WINDOW.swap(CLOSED, Ordering::AcqRel);
        if window > 0 {
            unsafe { PostMessageW(window as HWND, WM_SPLASH_CLOSE, 0, 0) };
        }
    }

    pub(super) fn focus() {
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

    unsafe fn run() {
        let instance = GetModuleHandleW(std::ptr::null());
        let class = wide("SylviaGMStarting");
        // The program's icon: tauri-build embeds it as 32512; Sylvia's resource.rc also as 1.
        let mut icon = LoadIconW(instance, 32512 as _);
        if icon.is_null() {
            icon = LoadIconW(instance, 1 as _);
        }
        let registration = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hIcon: icon,
            hIconSm: icon,
            hbrBackground: GetSysColorBrush(COLOR_WINDOW),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&registration);

        let scale = f64::from(GetDpiForSystem().max(96)) / 96.0;
        let mut metrics: NONCLIENTMETRICSW = std::mem::zeroed();
        metrics.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
        if SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            (&mut metrics as *mut NONCLIENTMETRICSW).cast(),
            0,
        ) != 0
        {
            let mut headline = metrics.lfMessageFont;
            headline.lfHeight = (f64::from(headline.lfHeight) * 1.5).round() as i32;
            headline.lfWeight = 600;
            HEADLINE_FONT.store(CreateFontIndirectW(&headline) as isize, Ordering::Release);
            NOTE_FONT.store(CreateFontIndirectW(&metrics.lfMessageFont) as isize, Ordering::Release);
        }

        let (width, height) = ((420.0 * scale) as i32, (150.0 * scale) as i32);
        let mut area: RECT = std::mem::zeroed();
        let (x, y) = if SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut area as *mut RECT).cast(), 0) != 0 {
            (
                area.left + (area.right - area.left - width) / 2,
                area.top + (area.bottom - area.top - height) / 2,
            )
        } else {
            (100, 100)
        };
        let title = wide(TITLE);
        // A caption without a system menu: no close button, and a taskbar button of its own.
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_CAPTION | WS_VISIBLE,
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
        if WINDOW.compare_exchange(0, window as isize, Ordering::AcqRel, Ordering::Acquire).is_err() {
            // Start-up finished before the window existed.
            DestroyWindow(window);
        }
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        for font in [&HEADLINE_FONT, &NOTE_FONT] {
            let font = font.swap(0, Ordering::AcqRel);
            if font != 0 {
                DeleteObject(font as _);
            }
        }
    }

    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_PAINT => {
                paint(window);
                0
            }
            // The player can't close it; it closes when the main window opens.
            WM_CLOSE => 0,
            WM_SPLASH_CLOSE => {
                DestroyWindow(window);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }

    unsafe fn paint(window: HWND) {
        let mut paint: PAINTSTRUCT = std::mem::zeroed();
        let context = BeginPaint(window, &mut paint);
        let mut client: RECT = std::mem::zeroed();
        GetClientRect(window, &mut client);
        FillRect(context, &client, GetSysColorBrush(COLOR_WINDOW));
        SetBkMode(context, TRANSPARENT as _);
        SetTextColor(context, GetSysColor(COLOR_WINDOWTEXT));
        let height = client.bottom - client.top;
        let margin = (client.right - client.left) / 16;
        let lines = [
            (HEADLINE, &HEADLINE_FONT, client.top + height / 5, client.top + height / 2),
            (NOTE, &NOTE_FONT, client.top + height / 2 + height / 20, client.bottom - height / 10),
        ];
        for (text, font, top, bottom) in lines {
            let font = font.load(Ordering::Acquire);
            let previous =
                if font != 0 { SelectObject(context, font as HFONT) } else { std::ptr::null_mut() };
            let mut text: Vec<u16> = text.encode_utf16().collect();
            let mut rectangle =
                RECT { left: client.left + margin, top, right: client.right - margin, bottom };
            DrawTextW(
                context,
                text.as_mut_ptr(),
                text.len() as i32,
                &mut rectangle,
                DT_CENTER | DT_WORDBREAK | DT_NOPREFIX,
            );
            if !previous.is_null() {
                SelectObject(context, previous);
            }
        }
        EndPaint(window, &paint);
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{HEADLINE, NOTE, TITLE};
    use gtk::prelude::*;
    use std::cell::RefCell;

    thread_local! {
        static WINDOW: RefCell<Option<gtk::Window>> = const { RefCell::new(None) };
    }

    pub(super) fn show() {
        if !gtk::is_initialized_main_thread() {
            return;
        }
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_title(TITLE);
        window.set_default_size(420, 150);
        window.set_resizable(false);
        window.set_deletable(false);
        window.set_position(gtk::WindowPosition::Center);
        // The player can't close it; it closes when the main window opens.
        window.connect_delete_event(|_, _| gtk::glib::Propagation::Stop);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
        column.set_valign(gtk::Align::Center);
        column.set_margin_start(24);
        column.set_margin_end(24);
        let headline = gtk::Label::new(None);
        headline.set_markup(&format!("<span size=\"x-large\" weight=\"bold\">{HEADLINE}</span>"));
        let note = gtk::Label::new(Some(NOTE));
        note.set_line_wrap(true);
        note.set_justify(gtk::Justification::Center);
        column.pack_start(&headline, false, false, 0);
        column.pack_start(&note, false, false, 0);
        window.add(&column);
        window.show_all();
        WINDOW.with(|slot| *slot.borrow_mut() = Some(window));
    }

    pub(super) fn close() {
        if let Some(window) = WINDOW.with(|slot| slot.borrow_mut().take()) {
            // SAFETY: the window was made on this (the GTK) thread and is not used again.
            unsafe { window.destroy() };
        }
    }

    pub(super) fn focus() {
        WINDOW.with(|slot| {
            if let Some(window) = slot.borrow().as_ref() {
                window.present();
            }
        });
    }
}
