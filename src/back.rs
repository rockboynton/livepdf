//! macOS: read a "back" request that mouse software sends as a swipe, not as a button.

use crate::worker::Ev;
use block2::RcBlock;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventType};
use std::ptr::NonNull;
use winit::event_loop::EventLoopProxy;

pub fn install(proxy: EventLoopProxy<Ev>) {
    let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        let e = unsafe { event.as_ref() };
        let ty = e.r#type();
        if ty == NSEventType::Swipe && e.deltaX() > 0.0 {
            let _ = proxy.send_event(Ev::Back);
        }
        event.as_ptr()
    });
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::Any, &handler) };
    // The monitor lives as long as the program.
    std::mem::forget(monitor);
}
