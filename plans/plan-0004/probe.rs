use super::*;
use std::ffi::c_void;
#[repr(C)] #[derive(Clone, Copy)] struct R { x: f64, y: f64, w: f64, h: f64 }
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCreateImage(r: R, opt: u32, id: u32, img: u32) -> *const c_void;
    static CGRectNull: R;
}
#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageDestinationCreateWithURL(u: *const c_void, t: *const c_void, n: usize, o: *const c_void) -> *mut c_void;
    fn CGImageDestinationAddImage(d: *mut c_void, i: *const c_void, o: *const c_void);
    fn CGImageDestinationFinalize(d: *mut c_void) -> bool;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(a: *const c_void, b: *const u8, n: isize, d: bool) -> *const c_void;
    fn CFStringCreateWithCString(a: *const c_void, s: *const i8, e: u32) -> *const c_void;
}
fn shot(window: &Window, path: &str) {
    use objc2::{msg_send, runtime::AnyObject};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::AppKit(h) = HasWindowHandle::window_handle(window).unwrap().as_raw() else { return };
    unsafe {
        let v: *mut AnyObject = h.ns_view.as_ptr().cast();
        let w: *mut AnyObject = msg_send![v, window];
        let n: isize = msg_send![w, windowNumber];
        let img = CGWindowListCreateImage(CGRectNull, 8, n as u32, 1);
        let url = CFURLCreateFromFileSystemRepresentation(std::ptr::null(), path.as_ptr(), path.len() as isize, false);
        let t = CFStringCreateWithCString(std::ptr::null(), c"public.png".as_ptr(), 0x08000100);
        if img.is_null() { println!("PROBE shot failed {path}"); return }
        let d = CGImageDestinationCreateWithURL(url, t, 1, std::ptr::null());
        CGImageDestinationAddImage(d, img, std::ptr::null());
        println!("PROBE shot {path} {}", CGImageDestinationFinalize(d));
    }
}
fn click(window: &Window, x: f64, y: f64) {
    use objc2::{class, msg_send, runtime::AnyObject};
    use objc2_foundation::NSPoint;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::AppKit(h) = HasWindowHandle::window_handle(window).unwrap().as_raw() else { return };
    let height = f64::from(window.viewport_size().height);
    unsafe {
        let v: *mut AnyObject = h.ns_view.as_ptr().cast();
        let w: *mut AnyObject = msg_send![v, window];
        let n: isize = msg_send![w, windowNumber];
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        for t in [1usize, 2] {
            let e: *mut AnyObject = msg_send![class!(NSEvent), mouseEventWithType: t, location: NSPoint::new(x, height - y),
                modifierFlags: 0usize, timestamp: 0f64, windowNumber: n, context: std::ptr::null_mut::<AnyObject>(),
                eventNumber: 0isize, clickCount: 1isize, pressure: 1f32];
            let _: () = msg_send![app, postEvent: e, atStart: false];
        }
    }
}
pub fn run(main: WindowHandle<App>, cx: &mut gpui::App) {
    let Ok(script) = std::env::var("PROBE") else { return };
    cx.spawn(async move |cx| {
        for line in script.split(';') {
            let p: Vec<&str> = line.split_whitespace().collect();
            if p.is_empty() { continue }
            if p[0] == "wait" {
                cx.background_executor().timer(Duration::from_millis(p[1].parse().unwrap())).await;
                continue;
            }
            let _ = cx.update(|cx| {
                let panel = main.read_with(cx, |a, _| a.gpu_pipeline_window).unwrap();
                match p[0] {
                    "click" => {
                        let (x, y): (f64, f64) = (p[1].parse().unwrap(), p[2].parse().unwrap());
                        panel.unwrap().update(cx, |_, w, _| click(w, x, y)).unwrap();
                    }
                    "next" => main.update(cx, |a, w, cx| a.handle_next_image(w, cx)).unwrap(),
                    "prev" => main.update(cx, |a, w, cx| a.handle_previous_image(w, cx)).unwrap(),
                    "panel" => panel.unwrap().update(cx, |_, w, _| shot(w, p[1])).unwrap(),
                    "main" => main.update(cx, |_, w, _| shot(w, p[1])).unwrap(),
                    "state" => main.update(cx, |a, _, cx| {
                        let i = a.viewer.current_image.as_ref().unwrap();
                        println!("PROBE {} {}x{} shown {:?} panel factor {:.4}", i.path.display(), i.width, i.height,
                            i.gpu_pipeline_render_size, a.gpu_pipeline_controls.read(cx).effective_resize_factor());
                    }).unwrap(),
                    "quit" => cx.quit(),
                    _ => panic!("{line}"),
                }
            });
        }
    }).detach();
}
