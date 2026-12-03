use std::cell::RefCell;
use std::fs::File;
use std::io::Write as _;
use std::os::fd::{AsFd as _, FromRawFd as _, OwnedFd};

use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::platform::wayland::WindowExtWayland as _;
use slint::winit_030::winit::raw_window_handle::{HasDisplayHandle as _, RawDisplayHandle};
use slint::winit_030::winit::window::{Icon, Window};
use slint::winit_030::{EventResult, WinitWindowAccessor as _};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::toplevel_icon::v1::client::xdg_toplevel_icon_manager_v1::XdgToplevelIconManagerV1;
use wayland_protocols::xdg::toplevel_icon::v1::client::xdg_toplevel_icon_v1::XdgToplevelIconV1;

use crate::icon::Finish;

struct Events;

impl Dispatch<WlRegistry, GlobalListContents> for Events {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Events: ignore XdgToplevelIconManagerV1);
delegate_noop!(Events: XdgToplevelIconV1);
delegate_noop!(Events: ignore WlShm);
delegate_noop!(Events: WlShmPool);
delegate_noop!(Events: ignore WlBuffer);

struct Wayland {
    connection: Connection,
    queue: EventQueue<Events>,
    manager: XdgToplevelIconManagerV1,
    shm: WlShm,
    given: Option<(XdgToplevel, Finish)>,
    kept: Option<(XdgToplevelIconV1, WlBuffer)>,
}

impl Wayland {
    fn connect(window: &Window) -> Option<Self> {
        let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: the display belongs to the window toolkit's connection, which stays open for
        // as long as the program runs.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        let (globals, mut queue) = registry_queue_init::<Events>(&connection).ok()?;
        let handle = queue.handle();
        let manager = globals.bind(&handle, 1..=1, ()).ok()?;
        let shm = globals.bind(&handle, 1..=1, ()).ok()?;
        queue.roundtrip(&mut Events).ok()?;
        Some(Self {
            connection,
            queue,
            manager,
            shm,
            given: None,
            kept: None,
        })
    }

    fn give(&mut self, window: &Window, finish: Finish) -> Option<()> {
        let pointer = window.xdg_toplevel()?;
        // SAFETY: winit hands out the xdg_toplevel of a window that is open during this call.
        let id = unsafe { ObjectId::from_ptr(XdgToplevel::interface(), pointer.as_ptr().cast()) };
        let toplevel = XdgToplevel::from_id(&self.connection, id.ok()?).ok()?;
        let before = match &self.given {
            Some((given, before)) if *given == toplevel => *before,
            _ => Finish::default(),
        };
        if before == finish {
            self.given = Some((toplevel, finish));
            return Some(());
        }
        let handle = self.queue.handle();
        let made = (finish != Finish::default()).then(|| {
            let icon = self.manager.create_icon(&handle, ());
            icon.set_name(format!("{}-{}", crate::APP_ID, finish.key()));
            let buffer = self.buffer(finish, &handle);
            if let Some(buffer) = &buffer {
                icon.add_buffer(buffer, 1);
            }
            (icon, buffer)
        });
        self.manager
            .set_icon(&toplevel, made.as_ref().map(|(icon, _)| icon));
        if let Some((icon, buffer)) = self.kept.take() {
            icon.destroy();
            buffer.destroy();
        }
        self.kept = match made {
            Some((icon, Some(buffer))) => Some((icon, buffer)),
            Some((icon, None)) => {
                icon.destroy();
                None
            }
            None => None,
        };
        self.given = Some((toplevel, finish));
        let _ = self.connection.flush();
        let _ = self.queue.dispatch_pending(&mut Events);
        window.request_redraw();
        Some(())
    }

    fn buffer(&self, finish: Finish, handle: &QueueHandle<Events>) -> Option<WlBuffer> {
        let (width, height, pixels) = crate::icon::pixels(finish)?;
        if width != height {
            return None;
        }
        let bytes: Vec<u8> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[red, green, blue, alpha]| {
                let times = |colour: u8| ((u16::from(colour) * u16::from(alpha) + 127) / 255) as u8;
                [times(blue), times(green), times(red), alpha]
            })
            .collect();
        // SAFETY: the name is a NUL-terminated string and the call only returns a new descriptor.
        let fd = unsafe { libc::memfd_create(c"coldplate-icon".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        // SAFETY: memfd_create has just returned this descriptor and nothing else owns it.
        let mut file = File::from(unsafe { OwnedFd::from_raw_fd(fd) });
        file.write_all(&bytes).ok()?;
        let side = i32::try_from(width).ok()?;
        let pool = self
            .shm
            .create_pool(file.as_fd(), i32::try_from(bytes.len()).ok()?, handle, ());
        let buffer = pool.create_buffer(
            0,
            side,
            side,
            side * 4,
            wl_shm::Format::Argb8888,
            handle,
            (),
        );
        pool.destroy();
        Some(buffer)
    }
}

#[derive(Default)]
struct Shown {
    finish: Finish,
    followed: bool,
    wayland: Option<Option<Wayland>>,
    x11: Option<(slint::winit_030::winit::window::WindowId, Finish)>,
}

impl Shown {
    fn give(&mut self, window: &Window) {
        let finish = self.finish;
        if window.xdg_toplevel().is_none() {
            if self.x11 != Some((window.id(), finish)) {
                let icon = (finish != Finish::default())
                    .then(|| crate::icon::pixels(finish))
                    .flatten()
                    .and_then(|(width, height, pixels)| {
                        Icon::from_rgba(pixels, width, height).ok()
                    });
                window.set_window_icon(icon);
                self.x11 = Some((window.id(), finish));
            }
            return;
        }
        let wayland = self.wayland.get_or_insert_with(|| Wayland::connect(window));
        if let Some(wayland) = wayland {
            let _ = wayland.give(window, finish);
        }
    }
}

thread_local! {
    static SHOWN: RefCell<Shown> = RefCell::default();
}

fn give(window: &slint::Window) {
    SHOWN.with_borrow_mut(|shown| window.with_winit_window(|window| shown.give(window)));
}

pub fn follow(window: &slint::Window, finish: Finish) {
    SHOWN.with_borrow_mut(|shown| {
        shown.finish = finish;
        shown.followed = true;
    });
    window.on_winit_window_event(|window, event| {
        heard(window, event);
        EventResult::Propagate
    });
    give(window);
}

pub fn heard(window: &slint::Window, event: &WindowEvent) {
    let changed = matches!(
        event,
        WindowEvent::Resized(_)
            | WindowEvent::Focused(true)
            | WindowEvent::ScaleFactorChanged { .. }
    );
    if changed && SHOWN.with_borrow(|shown| shown.followed) {
        give(window);
    }
}

pub fn show(window: &slint::Window, finish: Finish) {
    SHOWN.with_borrow_mut(|shown| shown.finish = finish);
    give(window);
}
