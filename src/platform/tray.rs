//! The notification area icon and its menu.

use std::sync::Arc;

use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// The resource id `winresource` gives the executable's icon.
#[cfg(windows)]
const ICON_RESOURCE: u16 = 1;

/// The icon of the executable. Windows has it as a resource; elsewhere there is
/// none, so it is drawn from the same image the window uses.
fn icon() -> Option<Icon> {
    #[cfg(windows)]
    return Icon::from_resource(ICON_RESOURCE, None).ok();
    #[cfg(not(windows))]
    {
        let image =
            eframe::icon_data::from_png_bytes(include_bytes!("../../assets/enitimer.png")).ok()?;
        Icon::from_rgba(image.rgba, image.width, image.height).ok()
    }
}

/// What the user asks of the app from outside its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    Open,
    Quit,
}

/// The icon stays while this is alive.
pub struct Tray(#[expect(dead_code, reason = "dropping it removes the icon")] TrayIcon);

impl Tray {
    /// Must be called on the thread that runs the window's event loop. `None`
    /// if the system does not accept the icon.
    pub fn new(on_event: impl Fn(ShellEvent) + Clone + Send + Sync + 'static) -> Option<Self> {
        let open = MenuItem::new("Abrir", true, None);
        let quit = MenuItem::new("Salir", true, None);
        let menu = Menu::new();
        menu.append_items(&[&open, &quit]).ok()?;

        let icon = TrayIconBuilder::new()
            .with_icon(icon()?)
            .with_tooltip("EniTimer")
            .with_menu(Box::new(menu))
            // The left click opens the app; the menu is on the right one.
            .with_menu_on_left_click(false)
            .build()
            .ok()?;

        let (open, quit) = (open.id().clone(), quit.id().clone());
        let from_menu = on_event.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if event.id == open {
                from_menu(ShellEvent::Open);
            } else if event.id == quit {
                from_menu(ShellEvent::Quit);
            }
        })));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                on_event(ShellEvent::Open);
            }
        }));

        Some(Self(icon))
    }
}
