// SPDX-License-Identifier: MPL-2.0
//! The event loop and its window: the main one, or the mini player that stands in for it. It goes on without a window while the app is in the
//! notification area: closing the window drops everything that draws it. Blitz's own application
//! ends with its last window, so this one wraps it, made anew each time the window opens.

use std::cell::RefCell;
use std::error::Error;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, OnceLock, Weak, mpsc};
use std::time::Duration;

use blitz_dom::DocumentConfig;
use blitz_html::HtmlProvider;
use blitz_shell::{BlitzShellProxy, DataUriNetProvider, WindowConfig, create_default_event_loop};
use dioxus_native::prelude::*;
use dioxus_native::{
    DioxusDocument, DioxusNativeApplication, DioxusNativeWindowRenderer, RendererOptions,
};
use soundfolk_core::app::App;
use soundfolk_core::{share, state, tray};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

use crate::host::WindowState;
use crate::mini::{self, Display};
use crate::player::player;
use crate::player::windows::Windows;
use crate::ui::keys;

/// What the services ask of the event loop.
pub enum Request {
    Open(Which),
    /// Opens the main window, unless one is up: nothing else leads back to the app.
    Keep,
    /// The app was launched again, with this link or none.
    Launched(Option<String>),
    /// Hides the window that is up, or shows the last one.
    Toggle,
    /// This window had the time to show that it is in sight.
    Looked(WindowId),
    /// The size of the mini player.
    Compact(bool),
    Quit,
    /// Something for the main thread.
    Run(Box<dyn FnOnce() + Send>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Which {
    Main,
    Mini,
    /// The one shown last.
    Last,
}

/// Sends requests to the event loop, from any thread.
#[derive(Clone)]
pub struct Requests {
    queue: Sender<Request>,
    wake: EventLoopProxy,
}

impl Requests {
    pub fn send(&self, request: Request) {
        // The event loop is gone: the app is quitting, there is nothing left to ask.
        let _ = self.queue.send(request);
        self.wake.wake_up();
    }
}

static REQUESTS: OnceLock<Requests> = OnceLock::new();

/// Sends a request from the window.
pub fn ask(request: Request) {
    REQUESTS.get().expect("set with the shell").send(request);
}

thread_local! {
    /// The window being opened, as its page finds it: Blitz keeps it to itself.
    static OPENED: RefCell<Option<Weak<dyn Window>>> = const { RefCell::new(None) };
}

/// For the root of a page: tells the event loop its window. Returns it.
pub fn use_window() -> Weak<dyn Window> {
    use_hook(|| {
        let window = Arc::downgrade(&consume_context::<Arc<dyn Window>>());
        OPENED.set(Some(window.clone()));
        window
    })
}

/// What the two windows draw.
#[derive(Clone, Copy)]
pub struct Pages {
    pub main: fn() -> Element,
    pub mini: fn() -> Element,
}

/// The event loop before it runs: the services start with its [`Requests`].
pub struct Shell {
    event_loop: EventLoop,
    requests: Receiver<Request>,
    pages: Pages,
    /// The window to start with; `None` stays in the notification area.
    first: Option<Which>,
    state: Arc<WindowState>,
}

/// The window that is up.
struct Up {
    application: DioxusNativeApplication,
    window: Weak<dyn Window>,
    mini: bool,
}

impl Up {
    fn window(&self) -> Option<Arc<dyn Window>> {
        self.window.upgrade()
    }

    fn is(&self, id: WindowId) -> bool {
        self.window().is_some_and(|window| window.id() == id)
    }

    /// `None`: Wayland does not tell.
    fn is_minimized(&self) -> Option<bool> {
        self.window().and_then(|window| window.is_minimized())
    }

    fn minimized(&self) -> bool {
        self.is_minimized() == Some(true)
    }

    fn reveal(&self) {
        if let Some(window) = self.window() {
            if self.minimized() {
                window.set_minimized(false);
            }
            window.focus_window();
        }
    }
}

/// Where a window was, which Wayland does not tell, and its size.
type Geometry = (Option<PhysicalPosition<i32>>, PhysicalSize<u32>);

fn main_attributes(left: Option<Geometry>) -> WindowAttributes {
    let attributes = WindowAttributes::default().with_title("Soundfolk (Blitz)");
    let Some((position, size)) = left else {
        return attributes.with_surface_size(LogicalSize::new(480.0, 720.0));
    };
    let attributes = attributes.with_surface_size(size);
    match position {
        Some(position) => attributes.with_position(position),
        None => attributes,
    }
}

/// Whether bringing a window back takes a new one: it may be minimized or covered, and nothing says
/// so nor undoes it (Wayland).
fn opens_again(minimized: Option<bool>, focused: bool) -> bool {
    minimized.is_none() && !focused
}

/// What the icon does to the window that is up.
#[derive(Debug, PartialEq)]
enum Click {
    Hide,
    Show,
    /// Hides it if it is in sight ([`Sight`]).
    Look,
}

fn click(minimized: Option<bool>, focused: bool) -> Click {
    match minimized {
        Some(true) => Click::Show,
        Some(false) => Click::Hide,
        None if focused => Click::Hide,
        None => Click::Look,
    }
}

/// Tells whether a window is in sight where nothing says so (Wayland): a compositor asks for no
/// new frame from a window that is not. Drawn twice, the second time at the compositor's request.
struct Sight {
    id: WindowId,
    drawn: bool,
}

impl Sight {
    /// How long the compositor has to answer: many frames, and hardly a wait after a click.
    const WAIT: Duration = Duration::from_millis(250);

    /// At each drawing: whether the window is in sight.
    fn drawn(&mut self) -> bool {
        std::mem::replace(&mut self.drawn, true)
    }
}

struct Running {
    app: App,
    pages: Pages,
    window: Option<Up>,
    last: Windows,
    /// Where the main window was when it was closed.
    geometry: Option<Geometry>,
    requests: Receiver<Request>,
    wake: EventLoopProxy,
    first: Option<Which>,
    state: Arc<WindowState>,
    modifiers: ModifiersState,
    /// The window the icon was clicked for, until it is known to be in sight or not.
    sight: Option<Sight>,
}

impl Running {
    /// Opens a window in place of the one that is up, or brings that one to the front.
    fn open(&mut self, event_loop: &dyn ActiveEventLoop, which: Which) {
        let mini = match which {
            Which::Main => false,
            Which::Mini => true,
            Which::Last => self.last.mini,
        };
        let focused = self.state.focused.load(Ordering::Relaxed);
        if let Some(up) = self.window.as_ref().filter(|up| up.mini == mini)
            && !opens_again(up.is_minimized(), focused)
        {
            up.reveal();
            return self.shown(true);
        }
        self.leave(false);
        let attributes = if mini {
            self.mini_attributes(event_loop)
        } else {
            main_attributes(self.geometry)
        };
        let draw = if mini {
            self.pages.mini
        } else {
            self.pages.main
        };
        // Once the new one is there: the app never goes without a window to come back from.
        let up = self.build(event_loop, attributes, draw, mini);
        if mini && let Some(window) = up.window() {
            // X11: asked before the window is there, it goes unheard.
            window.set_window_level(WindowLevel::AlwaysOnTop);
        }
        up.reveal();
        self.window = Some(up);
        self.sight = None;
        give_back();
        self.state.mini.store(mini, Ordering::Relaxed);
        self.shown(true);
        if self.last.mini != mini {
            self.last.mini = mini;
            player().save_last_window(mini);
        }
    }

    fn toggle(&mut self, event_loop: &dyn ActiveEventLoop) {
        let focused = self.state.focused.load(Ordering::Relaxed);
        let Some(window) = self.window.as_ref().and_then(Up::window) else {
            return self.open(event_loop, Which::Last);
        };
        match click(window.is_minimized(), focused) {
            Click::Hide => self.close(event_loop),
            Click::Show => self.open(event_loop, Which::Last),
            // A second click while the first one waits for its answer.
            Click::Look if self.sight.is_some() => {}
            Click::Look => {
                let id = window.id();
                self.sight = Some(Sight { id, drawn: false });
                window.request_redraw();
            }
        }
    }

    /// Before the window is drawn: whether that answers the click on the icon, by hiding it.
    fn looked(&mut self) -> bool {
        let Some(sight) = &mut self.sight else {
            return false;
        };
        if sight.drawn() {
            self.sight = None;
            return true;
        }
        if let Some(window) = self.window.as_ref().and_then(Up::window) {
            // The next drawing waits for the compositor to ask for it.
            window.pre_present_notify();
            window.request_redraw();
        }
        false
    }

    fn mini_attributes(&self, event_loop: &dyn ActiveEventLoop) -> WindowAttributes {
        let size = mini::size(player().view().compact);
        // Held by its limits: some window managers never resize a window that is not resizable.
        let attributes = WindowAttributes::default()
            .with_title("Soundfolk (Blitz) mini player")
            .with_surface_size(size)
            .with_min_surface_size(size)
            .with_max_surface_size(size)
            .with_decorations(false)
            .with_window_level(WindowLevel::AlwaysOnTop);
        #[cfg(target_os = "linux")]
        let attributes = {
            use winit::platform::x11::{ActiveEventLoopExtX11, WindowAttributesX11, WindowType};
            if event_loop.is_x11() {
                // Kept out of the taskbar.
                let utility =
                    WindowAttributesX11::default().with_x11_window_type(vec![WindowType::Utility]);
                attributes.with_platform_attributes(Box::new(utility))
            } else {
                attributes
            }
        };
        let displays: Vec<_> = event_loop
            .available_monitors()
            .filter_map(|monitor| Display::of(&monitor))
            .collect();
        let main = self.window.as_ref().and_then(Up::window);
        let home = main
            .and_then(|window| window.current_monitor())
            .or_else(|| event_loop.primary_monitor())
            .and_then(|monitor| Display::of(&monitor))
            .or_else(|| displays.first().copied());
        match mini::placement(self.last.position, size, &displays, home) {
            Some(position) => attributes.with_position(position),
            None => attributes,
        }
    }

    fn build(
        &self,
        event_loop: &dyn ActiveEventLoop,
        attributes: WindowAttributes,
        draw: fn() -> Element,
        mini: bool,
    ) -> Up {
        let (proxy, queue) = BlitzShellProxy::new(self.wake.clone());
        let document = DioxusDocument::new(
            VirtualDom::new(draw),
            DocumentConfig {
                html_parser_provider: Some(Arc::new(HtmlProvider)),
                // Images come as `data:` addresses: the page itself reaches no network.
                net_provider: Some(DataUriNetProvider::shared(None)),
                ..Default::default()
            },
        );
        let window = WindowConfig::with_attributes(
            Box::new(document) as _,
            DioxusNativeWindowRenderer::with_options(RendererOptions::default()),
            attributes,
        );
        let mut application = DioxusNativeApplication::new(proxy, queue, window);
        application.can_create_surfaces(event_loop);
        Up {
            application,
            window: OPENED.take().expect("both pages call use_window"),
            mini,
        }
    }

    /// Keeps where the window that is up is, before it closes.
    fn leave(&mut self, quitting: bool) {
        let Some(up) = &self.window else { return };
        let Some(window) = up.window() else { return };
        let position = window.outer_position().ok();
        if !up.mini {
            self.geometry = Some((position, window.surface_size()));
        } else if let Some(position) = position {
            self.last.position = Some(position);
            player().save_mini_position(position, quitting);
        }
    }

    /// Frees the window; the app goes on when its icon is there to come back from.
    fn close(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.leave(false);
        self.window = None;
        self.sight = None;
        self.state.mini.store(false, Ordering::Relaxed);
        self.state.focused.store(false, Ordering::Relaxed);
        self.shown(false);
        give_back();
        if !self.app.menu().available() {
            event_loop.exit();
        }
    }

    fn set_compact(&mut self, event_loop: &dyn ActiveEventLoop, compact: bool) {
        let Some(up) = self.window.as_mut().filter(|up| up.mini) else {
            return;
        };
        let Some(window) = up.window() else { return };
        if let Some(size) = mini::resize(&*window, compact) {
            let resized = WindowEvent::SurfaceResized(size);
            up.application
                .window_event(event_loop, window.id(), resized);
        }
    }

    /// Tells the icon's menu: Hide or Show.
    fn shown(&self, shown: bool) {
        self.state.shown.store(shown, Ordering::Relaxed);
        tray::show_window_state(&self.app, shown);
    }
}

/// Gives the free part of the heap back to the system: most of what the window took.
fn give_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: `malloc_trim` only gives free heap pages back to the system; it is thread-safe.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// The shortcut of a key, for when the page does not get it.
fn pressed(key: &winit::keyboard::Key, held: ModifiersState) -> Option<keys::Shortcut> {
    let mut modifiers = Modifiers::empty();
    modifiers.set(Modifiers::CONTROL, held.control_key());
    modifiers.set(Modifiers::META, held.meta_key());
    modifiers.set(Modifiers::ALT, held.alt_key());
    modifiers.set(Modifiers::SHIFT, held.shift_key());
    let key = match key {
        winit::keyboard::Key::Character(text) => Key::Character(text.to_string()),
        winit::keyboard::Key::Named(key) => Key::Named(*key),
        _ => return None,
    };
    keys::shortcut(&key, modifiers)
}

impl ApplicationHandler for Running {
    fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        if let Some(first) = self.first.take() {
            self.open(event_loop, first);
        }
    }

    fn new_events(&mut self, event_loop: &dyn ActiveEventLoop, cause: StartCause) {
        if let Some(up) = &mut self.window {
            up.application.new_events(event_loop, cause);
        }
    }

    fn proxy_wake_up(&mut self, event_loop: &dyn ActiveEventLoop) {
        while let Ok(request) = self.requests.try_recv() {
            match request {
                Request::Toggle => self.toggle(event_loop),
                Request::Looked(id) => {
                    if self.sight.take_if(|sight| sight.id == id).is_some() {
                        self.open(event_loop, Which::Last);
                    }
                }
                Request::Keep if self.window.is_some() => {}
                Request::Keep => self.open(event_loop, Which::Main),
                Request::Open(which) => self.open(event_loop, which),
                Request::Launched(link) => {
                    // At once with the window: the page it may replace would take the link.
                    let opened = link.is_some_and(|link| share::opened(&self.app, &link));
                    self.open(event_loop, if opened { Which::Main } else { Which::Last });
                }
                Request::Compact(compact) => self.set_compact(event_loop, compact),
                Request::Quit => {
                    self.leave(true);
                    return event_loop.exit();
                }
                Request::Run(job) => job(),
            }
        }
        if let Some(up) = &mut self.window {
            up.application.proxy_wake_up(event_loop);
        }
    }

    fn window_event(&mut self, event_loop: &dyn ActiveEventLoop, id: WindowId, event: WindowEvent) {
        // The window that has just been replaced still has events to come.
        if !self.window.as_ref().is_some_and(|up| up.is(id)) {
            return;
        }
        if matches!(event, WindowEvent::RedrawRequested) && self.looked() {
            return self.close(event_loop);
        }
        let asked = matches!(event, WindowEvent::RedrawRequested) && self.sight.is_some();
        let mut shortcut = None;
        match &event {
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::Focused(focused) => {
                self.state.focused.store(*focused, Ordering::Relaxed);
                if *focused {
                    player().reload_recipes();
                }
            }
            // Here rather than in the page, which gets no key while nothing has the focus.
            WindowEvent::KeyboardInput {
                is_synthetic: false,
                event,
                ..
            } => {
                player().set_keyboard(true);
                if event.state.is_pressed() {
                    shortcut = pressed(&event.logical_key, self.modifiers);
                }
            }
            WindowEvent::PointerButton { .. } => player().set_keyboard(false),
            _ => {}
        }
        // Minimized and back: the menu offers what it would do.
        if let (
            Some(up),
            WindowEvent::Focused(_) | WindowEvent::Occluded(_) | WindowEvent::SurfaceResized(_),
        ) = (&self.window, &event)
        {
            self.shown(!up.minimized());
        }
        if matches!(event, WindowEvent::CloseRequested) {
            // The mini player has no button for it, but a window manager has a shortcut: that is a
            // return to the main window.
            if self.window.as_ref().is_some_and(|up| up.mini) {
                self.open(event_loop, Which::Main);
            } else {
                self.close(event_loop);
            }
        } else if let Some(up) = &mut self.window {
            let application = &mut up.application;
            let seen = keys::reaches_page(|| application.window_event(event_loop, id, event));
            if let (false, Some(shortcut)) = (seen, shortcut) {
                player().press(shortcut);
            }
        }
        if asked {
            // From here, for the app's own drawing not to count.
            state::spawn(async move {
                tokio::time::sleep(Sight::WAIT).await;
                ask(Request::Looked(id));
            });
        }
    }

    fn about_to_wait(&mut self, event_loop: &dyn ActiveEventLoop) {
        if let Some(up) = &mut self.window {
            up.application.about_to_wait(event_loop);
        }
    }
}

impl Shell {
    /// `first` is the window to start with; `None` starts without one.
    pub fn new(pages: Pages, first: Option<Which>) -> (Self, Requests) {
        let event_loop = create_default_event_loop();
        let wake = event_loop.create_proxy();
        let (queue, requests) = mpsc::channel();
        let asking = REQUESTS.get_or_init(|| Requests { queue, wake }).clone();
        let shell = Self {
            event_loop,
            requests,
            pages,
            first,
            state: Arc::default(),
        };
        (shell, asking)
    }

    pub fn window_state(&self) -> Arc<WindowState> {
        self.state.clone()
    }

    /// Shows the icon and the window, until the app quits.
    pub fn run(self, app: &App) -> Result<(), Box<dyn Error>> {
        if self.first.is_none() {
            tray::show_window_state(app, false);
        }
        #[cfg(target_os = "linux")]
        tray::icon::start(app, None);
        // No icon on the other systems yet: the window opens, and closing it quits.
        #[cfg(not(target_os = "linux"))]
        app.menu().set_available(false);
        let wake = self.event_loop.create_proxy();
        self.event_loop.run_app(Running {
            app: app.clone(),
            pages: self.pages,
            window: None,
            last: player().windows(),
            geometry: None,
            requests: self.requests,
            wake,
            // Hidden, only if the icon is there to come back from.
            first: self
                .first
                .or((!app.menu().available()).then_some(Which::Last)),
            state: self.state,
            modifiers: ModifiersState::empty(),
            sight: None,
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use winit::dpi::{Position, Size};

    use super::*;

    #[test]
    fn a_window_that_may_be_out_of_sight_is_opened_again() {
        // Wayland: nothing to do for the one in use.
        assert!(opens_again(None, false));
        assert!(!opens_again(None, true));
        // X11 tells, and brings it back.
        assert!(!opens_again(Some(true), false));
        assert!(!opens_again(Some(false), false));
    }

    #[test]
    fn the_icon_hides_only_a_window_in_sight() {
        assert_eq!(click(Some(false), false), Click::Hide);
        assert_eq!(click(Some(true), false), Click::Show);
        // Wayland: the one in use is in sight, for the others it takes a look.
        assert_eq!(click(None, true), Click::Hide);
        assert_eq!(click(None, false), Click::Look);

        let mut sight = Sight {
            id: WindowId::from_raw(1),
            drawn: false,
        };
        // The first drawing is the one the app asked for.
        assert!(!sight.drawn());
        assert!(sight.drawn());
    }

    #[test]
    fn the_main_window_comes_back_as_it_was() {
        let (at, size) = (PhysicalPosition::new(300, 40), PhysicalSize::new(620, 700));
        let back = main_attributes(Some((Some(at), size)));
        assert_eq!(back.position, Some(Position::Physical(at)));
        assert_eq!(back.surface_size, Some(Size::Physical(size)));
        // Wayland: the size alone.
        let back = main_attributes(Some((None, size)));
        assert_eq!(back.position, None);
        assert_eq!(back.surface_size, Some(Size::Physical(size)));
    }
}
