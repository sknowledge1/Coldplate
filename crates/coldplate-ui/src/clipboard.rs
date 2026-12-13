use std::cell::RefCell;
use std::fmt::Arguments;
use std::ops::ControlFlow;
use std::rc::Rc;
use std::time::Duration;

use i_slint_core::{InternalToken, SlintContextWeak};
use slint::platform::{Clipboard, EventLoopProxy, PlatformError, WindowAdapter};
use slint::winit_030::WinitWindowAccessor as _;
use slint::winit_030::winit::raw_window_handle::{HasDisplayHandle as _, RawDisplayHandle};
use slint::winit_030::winit::window::WindowAttributes;

thread_local! {
    static WAYLAND: RefCell<Option<smithay_clipboard::Clipboard>> = const { RefCell::new(None) };
}

pub fn heard(window: &slint::Window) {
    if WAYLAND.with_borrow(Option::is_some) {
        return;
    }
    let display = window.with_winit_window(|window| match window.display_handle().ok()?.as_raw() {
        RawDisplayHandle::Wayland(display) => Some(display.display),
        _ => None,
    });
    let Some(display) = display.flatten() else {
        return;
    };
    // SAFETY: the display belongs to the window toolkit's connection, which stays open for as
    // long as the program runs.
    let clipboard = unsafe { smithay_clipboard::Clipboard::new(display.as_ptr()) };
    WAYLAND.with_borrow_mut(|slot| *slot = Some(clipboard));
}

pub struct Platform(i_slint_backend_winit::Backend);

impl Platform {
    pub fn new(
        renderer: &str,
        attributes: impl Fn(WindowAttributes) -> WindowAttributes + 'static,
    ) -> Result<Self, PlatformError> {
        i_slint_backend_winit::Backend::builder()
            .with_renderer_name(renderer)
            .with_window_attributes_hook(attributes)
            .build()
            .map(Self)
    }
}

impl slint::platform::Platform for Platform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        self.0.create_window_adapter()
    }

    fn run_event_loop(&self) -> Result<(), PlatformError> {
        self.0.run_event_loop()
    }

    fn process_events(
        &self,
        timeout: Option<Duration>,
        token: InternalToken,
    ) -> Result<ControlFlow<()>, PlatformError> {
        self.0.process_events(timeout, token)
    }

    fn bind_context(&self, context: SlintContextWeak, token: InternalToken) {
        self.0.bind_context(context, token);
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        self.0.new_event_loop_proxy()
    }

    fn duration_since_start(&self) -> Duration {
        self.0.duration_since_start()
    }

    fn click_interval(&self) -> Duration {
        self.0.click_interval()
    }

    fn cursor_flash_cycle(&self) -> Duration {
        self.0.cursor_flash_cycle()
    }

    fn set_clipboard_text(&self, text: &str, clipboard: Clipboard) {
        let stored = WAYLAND.with_borrow(|wayland| {
            let wayland = wayland.as_ref()?;
            match clipboard {
                Clipboard::DefaultClipboard => wayland.store(text),
                Clipboard::SelectionClipboard => wayland.store_primary(text),
                _ => {}
            }
            Some(())
        });
        if stored.is_none() {
            self.0.set_clipboard_text(text, clipboard);
        }
    }

    fn clipboard_text(&self, clipboard: Clipboard) -> Option<String> {
        let loaded = WAYLAND.with_borrow(|wayland| {
            let wayland = wayland.as_ref()?;
            Some(match clipboard {
                Clipboard::DefaultClipboard => wayland.load().ok(),
                Clipboard::SelectionClipboard => wayland.load_primary().ok(),
                _ => None,
            })
        });
        loaded.unwrap_or_else(|| self.0.clipboard_text(clipboard))
    }

    fn debug_log(&self, arguments: Arguments) {
        self.0.debug_log(arguments);
    }

    fn open_url(&self, url: &str) -> Result<(), PlatformError> {
        self.0.open_url(url)
    }
}
