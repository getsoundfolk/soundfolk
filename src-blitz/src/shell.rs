// SPDX-License-Identifier: MPL-2.0
//! The event loop and its window. It goes on without a window while the app is in the
//! notification area: closing the window drops everything that draws it. Blitz's own application
//! ends with its last window, so this one wraps it, made anew each time the window opens.

use std::error::Error;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, mpsc};

use blitz_dom::DocumentConfig;
use blitz_html::HtmlProvider;
use blitz_shell::{BlitzShellProxy, WindowConfig, create_default_event_loop};
use dioxus_native::prelude::*;
use dioxus_native::{
    DioxusDocument, DioxusNativeApplication, DioxusNativeWindowRenderer, RendererOptions,
};
use soundfolk_core::app::App;
use soundfolk_core::tray;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{WindowAttributes, WindowId};

use crate::host::WindowState;
use crate::player::player;

/// What the services ask of the event loop.
pub enum Request {
    Open,
    Toggle,
    Quit,
    /// Something for the main thread.
    Run(Box<dyn FnOnce() + Send>),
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

/// The event loop before it runs: the services start with its [`Requests`].
pub struct Shell {
    event_loop: EventLoop,
    requests: Receiver<Request>,
    draw: fn() -> Element,
    hidden: bool,
    state: Arc<WindowState>,
}

struct Running {
    app: App,
    draw: fn() -> Element,
    window: Option<DioxusNativeApplication>,
    requests: Receiver<Request>,
    wake: EventLoopProxy,
    hidden: bool,
    state: Arc<WindowState>,
}

impl Running {
    fn open(&mut self, event_loop: &dyn ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let (proxy, queue) = BlitzShellProxy::new(self.wake.clone());
        let document = DioxusDocument::new(
            VirtualDom::new(self.draw),
            DocumentConfig {
                html_parser_provider: Some(Arc::new(HtmlProvider)),
                ..Default::default()
            },
        );
        let window = WindowConfig::with_attributes(
            Box::new(document) as _,
            DioxusNativeWindowRenderer::with_options(RendererOptions::default()),
            WindowAttributes::default()
                .with_title("Soundfolk (Blitz)")
                .with_surface_size(LogicalSize::new(480.0, 720.0)),
        );
        let mut application = DioxusNativeApplication::new(proxy, queue, window);
        application.can_create_surfaces(event_loop);
        self.window = Some(application);
        self.shown(true);
    }

    /// Frees the window; the app goes on when its icon is there to come back from.
    fn close(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.window = None;
        self.state.focused.store(false, Ordering::Relaxed);
        self.shown(false);
        give_back();
        if !self.app.menu().available() {
            event_loop.exit();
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

impl ApplicationHandler for Running {
    fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        if !self.hidden {
            self.open(event_loop);
        }
    }

    fn new_events(&mut self, event_loop: &dyn ActiveEventLoop, cause: StartCause) {
        if let Some(window) = &mut self.window {
            window.new_events(event_loop, cause);
        }
    }

    fn proxy_wake_up(&mut self, event_loop: &dyn ActiveEventLoop) {
        while let Ok(request) = self.requests.try_recv() {
            match request {
                Request::Toggle if self.window.is_some() => self.close(event_loop),
                Request::Open | Request::Toggle => self.open(event_loop),
                Request::Quit => return event_loop.exit(),
                Request::Run(job) => job(),
            }
        }
        if let Some(window) = &mut self.window {
            window.proxy_wake_up(event_loop);
        }
    }

    fn window_event(&mut self, event_loop: &dyn ActiveEventLoop, id: WindowId, event: WindowEvent) {
        match &event {
            WindowEvent::Focused(focused) => self.state.focused.store(*focused, Ordering::Relaxed),
            // Here rather than in the page, which gets no key while nothing has the focus.
            WindowEvent::KeyboardInput {
                is_synthetic: false,
                ..
            } => player().set_keyboard(true),
            WindowEvent::PointerButton { .. } => player().set_keyboard(false),
            _ => {}
        }
        if matches!(event, WindowEvent::CloseRequested) {
            self.close(event_loop);
        } else if let Some(window) = &mut self.window {
            window.window_event(event_loop, id, event);
        }
    }

    fn about_to_wait(&mut self, event_loop: &dyn ActiveEventLoop) {
        if let Some(window) = &mut self.window {
            window.about_to_wait(event_loop);
        }
    }
}

impl Shell {
    /// `draw` is the window's content; `hidden` starts without one.
    pub fn new(draw: fn() -> Element, hidden: bool) -> (Self, Requests) {
        let event_loop = create_default_event_loop();
        let wake = event_loop.create_proxy();
        let (queue, requests) = mpsc::channel();
        let shell = Self {
            event_loop,
            requests,
            draw,
            hidden,
            state: Arc::default(),
        };
        (shell, Requests { queue, wake })
    }

    pub fn window_state(&self) -> Arc<WindowState> {
        self.state.clone()
    }

    /// Shows the icon and the window, until the app quits.
    pub fn run(self, app: &App) -> Result<(), Box<dyn Error>> {
        if self.hidden {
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
            draw: self.draw,
            window: None,
            requests: self.requests,
            wake,
            hidden: self.hidden && app.menu().available(),
            state: self.state,
        })?;
        Ok(())
    }
}
