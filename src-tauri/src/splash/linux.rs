//! The starting window on Linux: an undecorated GTK window on the main thread showing the scene's
//! pixels through cairo, redrawn from a GLib timer. Text comes from cairo as coverage masks.

use super::paint::Mask;
use super::scene::{Font, Guarded, Typesetter, HEIGHT, WIDTH, ZOOM};
use super::TITLE;
use gtk::prelude::*;
use gtk::{cairo, gdk, glib};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

thread_local! {
    static WINDOW: RefCell<Option<gtk::Window>> = const { RefCell::new(None) };
}

/// Sets text with cairo's own text drawing, at the scene's device scale.
struct CairoText {
    scale: f64,
}

impl CairoText {
    /// The app's serif (--font-serif) and sans (--font-sans) faces, as the system names them.
    fn face(font: Font) -> (&'static str, cairo::FontWeight, f64) {
        match font {
            Font::Message => ("serif", cairo::FontWeight::Normal, 22.0),
            Font::Note => ("sans-serif", cairo::FontWeight::Normal, 12.5),
            Font::Number => ("sans-serif", cairo::FontWeight::Bold, 13.0),
            Font::Result => ("sans-serif", cairo::FontWeight::Bold, 24.0),
        }
    }

    fn set(&self, text: &str, font: Font) -> Option<Mask> {
        let (family, weight, size) = Self::face(font);
        let prepare = |context: &cairo::Context| {
            context.select_font_face(family, cairo::FontSlant::Normal, weight);
            context.set_font_size(size * self.scale);
        };
        let probe = cairo::ImageSurface::create(cairo::Format::A8, 1, 1).ok()?;
        let context = cairo::Context::new(&probe).ok()?;
        prepare(&context);
        let advance = context.text_extents(text).ok()?.x_advance();
        let font_extents = context.font_extents().ok()?;
        let width = (advance.ceil() as i32 + 6).max(1);
        let height = ((font_extents.ascent() + font_extents.descent()).ceil() as i32 + 2).max(1);
        let mut surface = cairo::ImageSurface::create(cairo::Format::A8, width, height).ok()?;
        {
            let context = cairo::Context::new(&surface).ok()?;
            prepare(&context);
            context.set_source_rgba(0.0, 0.0, 0.0, 1.0);
            context.move_to(3.0, 1.0 + font_extents.ascent());
            context.show_text(text).ok()?;
        }
        surface.flush();
        let stride = surface.stride() as usize;
        let (width, height) = (width as usize, height as usize);
        let data = surface.data().ok()?;
        let coverage =
            (0..height).flat_map(|y| data[y * stride..y * stride + width].iter().copied()).collect();
        Some(Mask { width, height, coverage })
    }
}

impl Typesetter for CairoText {
    fn mask(&mut self, text: &str, font: Font) -> Mask {
        self.set(text, font).unwrap_or(Mask { width: 0, height: 0, coverage: Vec::new() })
    }
}

/// Whether the desktop lets programs animate (GNOME's "Reduce animation" turns this off).
fn motion_allowed() -> bool {
    gtk::Settings::default().is_none_or(|settings| settings.property::<bool>("gtk-enable-animations"))
}

struct Painter {
    scene: Guarded,
    text: CairoText,
    surface: Option<cairo::ImageSurface>,
    start: Instant,
    motion: bool,
    device: i32,
}

impl Painter {
    fn draw(&mut self, context: &cairo::Context) {
        let t = self.start.elapsed().as_secs_f64();
        let (width, height) = (self.scene.width(), self.scene.height());
        let pixels = self.scene.render(t, self.motion, &mut self.text);
        if width == 0 || pixels.len() != width * height {
            return;
        }
        if self.surface.is_none() {
            self.surface =
                cairo::ImageSurface::create(cairo::Format::Rgb24, width as i32, height as i32).ok();
        }
        let Some(surface) = self.surface.as_mut() else { return };
        let stride = surface.stride() as usize;
        if let Ok(mut data) = surface.data() {
            // Rgb24 keeps each pixel as a native-endian 0x00RRGGBB word, as the scene does.
            for (y, row) in pixels.chunks_exact(width).enumerate() {
                let Some(line) = data.get_mut(y * stride..y * stride + width * 4) else { break };
                let (line, _) = line.as_chunks_mut::<4>();
                for (out, pixel) in line.iter_mut().zip(row) {
                    *out = pixel.to_ne_bytes();
                }
            }
        }
        surface.mark_dirty();
        let inverse = 1.0 / f64::from(self.device);
        context.scale(inverse, inverse);
        if context.set_source_surface(&*surface, 0.0, 0.0).is_ok() {
            let _ = context.paint();
        }
    }
}

pub(super) fn show(first_start: bool) {
    if !gtk::is_initialized_main_thread() {
        return;
    }
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title(TITLE);
    window.set_decorated(false);
    window.set_resizable(false);
    window.set_deletable(false);
    window.set_position(gtk::WindowPosition::Center);
    // The player can't close it; it closes when the main window opens.
    window.connect_delete_event(|_, _| glib::Propagation::Stop);
    // Dragging anywhere moves it, as a title bar would.
    window.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
    window.connect_button_press_event(|window, event| {
        if event.button() == 1 {
            let (x, y) = event.root();
            window.begin_move_drag(1, x as i32, y as i32, event.time());
        }
        glib::Propagation::Stop
    });

    let device = window.scale_factor().max(1);
    let scale = device as f32 * ZOOM;
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x5eed);
    let motion = motion_allowed();
    let mut text = CairoText { scale: f64::from(scale) };
    let (width, height) = ((WIDTH * scale).round() as usize, (HEIGHT * scale).round() as usize);
    let scene = Guarded::new(width, height, scale, first_start, seed, &mut text);
    let painter =
        Rc::new(RefCell::new(Painter { scene, text, surface: None, start: Instant::now(), motion, device }));

    let area = gtk::DrawingArea::new();
    area.set_size_request((WIDTH * ZOOM).round() as i32, (HEIGHT * ZOOM).round() as i32);
    area.connect_draw(move |_, context| {
        painter.borrow_mut().draw(context);
        glib::Propagation::Stop
    });
    window.add(&area);
    window.show_all();
    // About 30 frames a second while moving; with reduced motion, often enough to change the
    // message on time. The timer stops once the window has gone.
    let weak = area.downgrade();
    let every = Duration::from_millis(if motion { 33 } else { 250 });
    glib::timeout_add_local(every, move || match weak.upgrade() {
        Some(area) if WINDOW.with(|slot| slot.borrow().is_some()) => {
            area.queue_draw();
            glib::ControlFlow::Continue
        }
        _ => glib::ControlFlow::Break,
    });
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
