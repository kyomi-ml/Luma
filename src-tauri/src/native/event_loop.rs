//! Windows may discard RDW_INTERNALPAINT for a hidden HWND. eframe sets
//! Poll until that paint arrives, so a single repaint after hiding could
//! occupy an entire core until the next WM_TIMER. Keep the framework's
//! normal deadlines for visible windows and the floating lyrics viewport.
use luma_ui::eframe::{self, UserEvent};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::WindowId,
};

#[derive(Clone, Copy)]
struct Frame {
    started: Instant,
    in_tray: bool,
}

#[derive(Default, Clone)]
pub(super) struct Surface(Rc<Cell<Option<Frame>>>);
impl Surface {
    pub fn painted(&self, started: Instant, in_tray: bool) {
        self.0.set(Some(Frame { started, in_tray }));
    }
    fn deadline(&self, when: Instant) -> Instant {
        // egui can continuously request immediate frames while scrollbars
        // fade. Presentation need not block (e.g. behind another window).
        // Pace these requests from frame start without delaying input events.
        if let Some(frame) = self.0.get()
            && !frame.in_tray
        {
            return when.max(frame.started + Duration::from_millis(6));
        }
        when
    }
    fn wait(&self, flow: ControlFlow) -> ControlFlow {
        match (self.0.get(), flow) {
            (Some(Frame { in_tray: true, .. }), ControlFlow::Poll) => ControlFlow::Wait,
            _ => flow,
        }
    }
}

struct PlayerLoop<'a> {
    app: eframe::EframeWinitApplication<'a>,
    surface: Surface,
}

pub(super) fn run(
    options: eframe::NativeOptions,
    surface: Surface,
    create: eframe::AppCreator<'_>,
) -> Result<(), Box<dyn std::error::Error>> {
    let events = EventLoop::<UserEvent>::with_user_event().build()?;
    let app = eframe::create_native("Luma", options, create, &events);
    let mut handler = PlayerLoop { app, surface };
    events.run_app(&mut handler)?;
    // create_native owns the adapter/host creation result. Preserve the
    // startup fallback in main if it exited before producing a first frame.
    if handler.surface.0.get().is_none() {
        return Err("Luma native event loop exited before the first frame".into());
    }
    Ok(())
}

impl ApplicationHandler<UserEvent> for PlayerLoop<'_> {
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        self.app.about_to_wait(events);
        let flow = events.control_flow();
        let next = self.surface.wait(flow);
        if next != flow {
            // The tray subclass already owns a timer and a wake message
            // for external commands. Do not lose future viewport deadlines.
            events.set_control_flow(next);
        }
    }

    fn resumed(&mut self, events: &ActiveEventLoop) {
        self.app.resumed(events);
    }
    fn new_events(&mut self, events: &ActiveEventLoop, cause: StartCause) {
        self.app.new_events(events, cause);
    }
    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.app.window_event(events, id, event);
    }
    fn user_event(&mut self, events: &ActiveEventLoop, mut event: UserEvent) {
        if let UserEvent::RequestRepaint {
            viewport_id, when, ..
        } = &mut event
            && *viewport_id == eframe::egui::ViewportId::ROOT
        {
            *when = self.surface.deadline(*when);
        }
        self.app.user_event(events, event);
    }
    fn device_event(&mut self, events: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.app.device_event(events, id, event);
    }
    fn suspended(&mut self, events: &ActiveEventLoop) {
        self.app.suspended(events);
    }
    fn exiting(&mut self, events: &ActiveEventLoop) {
        self.app.exiting(events);
    }
    fn memory_warning(&mut self, events: &ActiveEventLoop) {
        self.app.memory_warning(events);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn immediate_animation_requests_share_one_deadline_only_while_visible() {
        let surface = Surface::default();
        let now = Instant::now();
        assert_eq!(surface.deadline(now), now);
        surface.painted(now, false);
        let due = now + Duration::from_millis(6);
        for delta in [0, 1, 2, 5, 6] {
            assert_eq!(surface.deadline(now + Duration::from_millis(delta)), due);
        }
        let later = now + Duration::from_millis(125);
        assert_eq!(surface.deadline(later), later);
        surface.painted(now, true);
        assert_eq!(surface.deadline(now), now);
    }
    #[test]
    fn only_a_hidden_root_with_a_tray_timer_can_park_after_a_dropped_paint() {
        let surface = Surface::default();
        assert_eq!(surface.wait(ControlFlow::Poll), ControlFlow::Poll);
        for in_tray in [false, true, true, false] {
            surface.painted(Instant::now(), in_tray);
            assert_eq!(
                surface.wait(ControlFlow::Poll),
                if in_tray {
                    ControlFlow::Wait
                } else {
                    ControlFlow::Poll
                }
            );
            let deadline = ControlFlow::WaitUntil(std::time::Instant::now());
            assert_eq!(surface.wait(deadline), deadline);
            assert_eq!(surface.wait(ControlFlow::Wait), ControlFlow::Wait);
        }
    }
}
