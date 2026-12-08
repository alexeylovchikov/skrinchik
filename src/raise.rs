//! Bringing the window to the front on Wayland with a token from the tray.
//!
//! Wayland lets a window come to the front only with an activation token the compositor gave
//! for something the user did, such as a click in the tray, and the window system library
//! does nothing when asked to focus a window there. The tray hands the token of the click on
//! to the window, which gives it to the compositor itself: on the window's own connection
//! (the same display), through the `xdg_activation_v1` interface, for the window's surface.
//! The compositor then brings the window back from where it was minimised and to the front.

use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_surface::WlSurface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::{self, XdgActivationV1};

struct Nothing;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Nothing {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<XdgActivationV1, ()> for Nothing {
    fn event(_: &mut Self, _: &XdgActivationV1, _: xdg_activation_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

/// Hands `token` to the compositor for this window. False where the window is not a Wayland
/// one or the compositor has no such interface.
pub fn activate(window: &(impl HasWindowHandle + HasDisplayHandle), token: &str) -> bool {
    let (Ok(w), Ok(d)) = (window.window_handle(), window.display_handle()) else { return false };
    let (RawWindowHandle::Wayland(w), RawDisplayHandle::Wayland(d)) = (w.as_raw(), d.as_raw()) else { return false };
    // the window system library keeps the display and the surface for as long as the window
    // is there, and this is called while it is
    let backend = unsafe { Backend::from_foreign_display(d.display.as_ptr().cast()) };
    let conn = Connection::from_backend(backend);
    let Ok((globals, mut queue)) = registry_queue_init::<Nothing>(&conn) else { return false };
    let Ok(activation) = globals.bind::<XdgActivationV1, _, _>(&queue.handle(), 1..=1, ()) else { return false };
    let Ok(id) = (unsafe { ObjectId::from_ptr(WlSurface::interface(), w.surface.as_ptr().cast()) }) else { return false };
    let Ok(surface) = WlSurface::from_id(&conn, id) else { return false };
    activation.activate(token.to_string(), &surface);
    activation.destroy();
    let _ = queue.roundtrip(&mut Nothing);
    true
}
