//! One software-rendered window. Keep native viewport and accessibility state
//! alongside the OS window so DPI changes and assistive actions reach egui.
use crate::app::Editor;
use egui::{Context, ViewportBuilder, ViewportId};
use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
use egui_winit::accesskit_winit as access;
use std::{num::NonZeroU32, sync::Arc, time::Instant};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle},
    window::{Window, WindowId},
};

enum Wake {
    Repaint(Instant),
    Access(access::Event),
}
impl From<access::Event> for Wake {
    fn from(e: access::Event) -> Self {
        Self::Access(e)
    }
}
struct View {
    state: egui_winit::State,
    surface: softbuffer::Surface<OwnedDisplayHandle, Arc<Window>>,
    window: Arc<Window>,
    editor: Editor,
    renderer: EguiSoftwareRender,
    first: bool,
}
struct Startup {
    ctx: Context,
    worker: std::thread::JoinHandle<(Editor, egui::FontDefinitions)>,
}
struct App {
    startup: Option<Startup>,
    builder: ViewportBuilder,
    proxy: EventLoopProxy<Wake>,
    next: Option<Instant>,
    view: Option<View>,
}
pub fn run(builder: ViewportBuilder) {
    // Overlap settings, font reads and Open With probing with native window
    // initialization. Window, renderer and style setup stay on the UI thread.
    let startup = {
        let ctx = Context::default();
        let worker_ctx = ctx.clone();
        Some(Startup {
            ctx,
            worker: std::thread::spawn(move || {
                (Editor::start(worker_ctx), crate::ui::load_fonts())
            }),
        })
    };
    let events = EventLoop::<Wake>::with_user_event()
        .build()
        .expect("window event loop");
    let mut app = App {
        startup,
        builder,
        proxy: events.create_proxy(),
        next: None,
        view: None,
    };
    events.run_app(&mut app).expect("window event loop");
}
impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.view.is_some() {
            return;
        }
        let Startup { ctx, worker } = self.startup.take().expect("first resume");

        let window = Arc::new(
            egui_winit::create_window(&ctx, el, &self.builder.clone().with_visible(false))
                .expect("create window"),
        );
        let mut state = egui_winit::State::new(
            ctx.clone(),
            ViewportId::ROOT,
            el,
            Some(window.scale_factor() as f32),
            window.theme(),
            None,
        );
        state.init_accesskit(el, &window, self.proxy.clone());
        let display = softbuffer::Context::new(el.owned_display_handle()).expect("display");
        let surface = softbuffer::Surface::new(&display, window.clone()).expect("software surface");
        let proxy = self.proxy.clone();
        ctx.set_request_repaint_callback(move |r| {
            if let Some(deadline) = Instant::now().checked_add(r.delay) {
                let _ = proxy.send_event(Wake::Repaint(deadline));
            }
        });
        #[cfg(windows)]
        crate::desktop::set_window(&window);
        let editor = {
            let (editor, fonts) = worker.join().expect("editor initialization");
            editor.attach(fonts);
            editor
        };

        self.view = Some(View {
            state,
            window: window.clone(),
            surface,
            editor,
            renderer: EguiSoftwareRender::new(ColorFieldOrder::Bgra)
                .with_caching(true)
                .with_allow_raster_opt(true)
                .with_convert_tris_to_rects(true),
            first: true,
        });
        #[cfg(not(windows))]
        window.set_visible(true);
        // Present immediately on Win32 and AppKit. Keep compositor-driven
        // initial sizing on Wayland, and retain the OS redraw on all backends.
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(view) = self.view.as_mut() {
            view.draw(el);
        }
        window.request_redraw();
    }
    fn user_event(&mut self, _: &ActiveEventLoop, event: Wake) {
        let Some(view) = &mut self.view else {
            return;
        };
        match event {
            Wake::Repaint(t) => self.next = Some(self.next.map_or(t, |old| old.min(t))),
            Wake::Access(e) => {
                if e.window_id != view.window.id() {
                    return;
                }
                match e.window_event {
                    access::WindowEvent::InitialTreeRequested => {
                        view.state.egui_ctx().enable_accesskit()
                    }
                    access::WindowEvent::AccessibilityDeactivated => {
                        view.state.egui_ctx().disable_accesskit()
                    }
                    access::WindowEvent::ActionRequested(request) => {
                        view.state.on_accesskit_action_request(request)
                    }
                }
                view.window.request_redraw();
            }
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let (Some(view), Some(t)) = (&self.view, self.next) {
            if t <= Instant::now() {
                self.next = None;
                view.window.request_redraw();
            }
        }
        el.set_control_flow(self.next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(view) = &mut self.view else {
            return;
        };
        let window = &view.window;
        if window.id() != id {
            return;
        }
        // egui-winit consumes paste shortcuts even when the clipboard only
        // contains files. Leave text fields and modal dialogs to egui.
        if let WindowEvent::KeyboardInput {
            event: key,
            is_synthetic: false,
            ..
        } = &event
        {
            let mods = view.state.egui_input().modifiers;
            if key.state.is_pressed()
                && !key.repeat
                && mods.command
                && !mods.alt
                && !mods.shift
                && matches!(&key.logical_key, winit::keyboard::Key::Character(c) if c.eq_ignore_ascii_case("v"))
                && !view.editor.busy
                && view.editor.panel.is_empty()
                && !view.state.egui_ctx().egui_wants_keyboard_input()
            {
                view.editor.paste();
                window.request_redraw();
                return;
            }
        }
        let response = view.state.on_window_event(window, &event);
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => view.draw(el),
            WindowEvent::Moved(_)
            | WindowEvent::ScaleFactorChanged { .. }
            | WindowEvent::Resized(_) => window.request_redraw(),
            _ if response.repaint => window.request_redraw(),
            _ => {}
        }
    }
}
impl View {
    fn draw(&mut self, el: &ActiveEventLoop) {
        let ctx = self.state.egui_ctx().clone();
        let window = &self.window;
        let mut raw = self.state.take_egui_input(window);
        let info = raw.viewports.entry(ViewportId::ROOT).or_default();
        egui_winit::update_viewport_info(info, &ctx, window, self.first);
        #[cfg(windows)]
        if let Some(monitor) = window.current_monitor() {
            use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
            use winit::platform::windows::MonitorHandleExtWindows;
            let mut native = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: the monitor comes from the live window and cbSize matches the buffer.
            if unsafe { GetMonitorInfoW(monitor.hmonitor() as _, &mut native) } != 0 {
                let area = native.rcWork;
                let scale = window.scale_factor() as f32;
                // fit_window reserves 65 logical units including the taskbar.
                // Windows reports the taskbar separately, leaving 40 for chrome.
                info.monitor_size = Some(
                    (egui::vec2(
                        (area.right - area.left) as f32,
                        (area.bottom - area.top) as f32,
                    ) / scale
                        + egui::vec2(0., 25.))
                        / ctx.zoom_factor(),
                );
            }
        }
        let mut viewport = info.clone();
        #[cfg(windows)]
        let first = self.first;
        self.first = false;
        let editor = &mut self.editor;
        let layout = || ctx.run_ui(raw, |ui| editor.draw(ui));
        // Win32 activation and the first egui font/layout pass are independent.
        // Keep the HWND, platform events and surface on the event-loop thread.
        #[cfg(windows)]
        let mut out = if first {
            std::thread::scope(|scope| {
                let pass = scope.spawn(layout);
                window.set_visible(true);
                pass.join().expect("first editor layout")
            })
        } else {
            layout()
        };
        #[cfg(not(windows))]
        let mut out = layout();
        if let Some(root) = out.viewport_output.remove(&ViewportId::ROOT) {
            if root
                .commands
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::Close))
            {
                el.exit();
                return;
            }
            egui_winit::process_viewport_commands(
                &ctx,
                &mut viewport,
                root.commands,
                window,
                &mut vec![],
            );
        }
        self.state
            .handle_platform_output(window, out.platform_output);
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        let primitives = ctx.tessellate(out.shapes, out.pixels_per_point);
        if self.surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buffer) = self.surface.buffer_mut() else {
            return;
        };
        self.renderer.render_to_canvas(
            size.width as usize,
            size.height as usize,
            &primitives,
            &out.textures_delta,
            out.pixels_per_point,
        );
        // Editor::draw paints the full client background on every frame.
        self.renderer.copy_canvas(&mut BufferMutRef::new(
            bytemuck::cast_slice_mut(&mut buffer),
            size.width as usize,
            size.height as usize,
        ));
        window.pre_present_notify();
        let _presented = buffer.present();
        #[cfg(feature = "e2e")]
        if _presented.is_ok() {
            if let Some(mut bench) = self.editor.bench.take() {
                bench.presented(&mut self.editor);
                self.editor.bench = Some(bench);
            }
        }
    }
}
