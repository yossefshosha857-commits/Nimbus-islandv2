//! Input-transparent animation. Windows owns minimize, close and confirmation dialogs.
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetWindowDC, ReleaseDC, StretchBlt, GdiFlush, SRCCOPY};
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetForegroundWindow, GetWindowRect, IsIconic, IsWindow, IsWindowVisible, GetWindow, GW_OWNER,
    ShowWindow, SW_SHOWNOACTIVATE, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
};
use crate::app::App;
use crate::control::{own_window, show_picture};
use crate::gfx::GdiTarget;
use crate::system::{Foreground, OpenWindow};

unsafe extern "system" fn layer_proc(hwnd: HWND, message:u32,
    w: windows::Win32::Foundation::WPARAM, l: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    DefWindowProcW(hwnd,message,w,l)
}

static PENDING: AtomicIsize = AtomicIsize::new(0);
const DURATION: f32 = 0.38;

// Out-of-context events run on the message loop thread. Do the work in tick,
// never re-enter the application from the native callback.
pub unsafe extern "system" fn on_minimize(
    _: HWINEVENTHOOK, _: u32, hwnd: HWND, _: i32, _: i32, _: u32, _: u32,
) {
    PENDING.store(hwnd.0 as isize, Ordering::Relaxed);
}

struct Tracked {
    window: OpenWindow,
    rect: RECT,
    seen: Instant,
}

struct Press {
    win: isize,
    at: Instant,
    close: bool,
    image: Option<GdiTarget>,
}

#[derive(Default)]
pub struct Motion {
    front: Option<Tracked>,
    previous: Option<Tracked>,
    layer: Option<Layer>,
    pressed: Option<Press>,
}

struct Layer {
    hwnd: HWND,
    start: Instant,
    closing: bool,
    image: GdiTarget,
    surface: GdiTarget,
    rect: RECT,
    tip: (i32,i32),
}

impl Drop for Layer {
    fn drop(&mut self) { unsafe { let _ = DestroyWindow(self.hwnd); } }
}

impl Motion {
    pub fn track(&mut self, front: Option<&Foreground>, enabled: bool) {
        if !enabled {
            *self = Self::default();
            return;
        }
        let now = Instant::now();
        let app = front.filter(|f| f.primary && !f.tool && f.pid != std::process::id()
            && !crate::system::is_desktop(f) && !f.process_name.is_empty());
        let current = app.map(|f| f.hwnd);
        if self.front.as_ref().is_some_and(|t| Some(t.window.window) != current) {
            self.previous = self.front.take();
            if let Some(t) = &mut self.previous { t.seen = now; }
        }
        let Some(f) = app else {return};
        let hwnd = HWND(f.hwnd as *mut _);
        let mut rect = RECT::default();
        unsafe {
            if IsIconic(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool()
                || GetWindowRect(hwnd, &mut rect).is_err()
                || GetWindow(hwnd,GW_OWNER).is_ok_and(|owner| !owner.is_invalid()) {
                return;
            }
        }
        if let Some(t) = &mut self.front {
            t.rect = rect;
            t.seen = now;
            return;
        }
        self.previous.take_if(|t| t.window.window == f.hwnd);
        let window = OpenWindow { window:f.hwnd, program:f.process_name.clone(), title:f.title.clone() };
        self.front = Some(Tracked { window, rect, seen:now });
    }

    // A window may lose focus just before destruction. Retain its bounds briefly
    // so the animation can still target its icon after the HWND is gone.
    fn transition(&mut self, minimized: isize, now: Instant) -> Option<(Tracked,bool)> {
        self.previous.take_if(|t| now.saturating_duration_since(t.seen) > Duration::from_millis(750));
        let pressed = self.pressed.as_ref().filter(|p| p.close && now.saturating_duration_since(p.at) < Duration::from_millis(950));
        for slot in [&mut self.front, &mut self.previous] {
            let Some(t) = slot.as_ref() else {continue};
            let id = t.window.window;
            let hwnd = HWND(id as *mut _);
            let closing = unsafe {
                !IsWindow(Some(hwnd)).as_bool() ||
                    (pressed.is_some_and(|p| p.win == id) && !IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool())
            };
            if minimized == id || closing {
                return slot.take().map(|t| (t,closing));
            }
        }
        None
    }

    // Store only one temporary image on a caption button press. A press by
    // itself never triggers an animation or sends a close command.
    pub fn press(&mut self, x:i32, y:i32) {
        use windows::Win32::UI::WindowsAndMessaging::{
            SendMessageTimeoutW, HTMINBUTTON, HTCLOSE, HTCLIENT, HTCAPTION, WM_NCHITTEST, SMTO_ABORTIFHUNG,
            WindowFromPoint, GetAncestor, GA_ROOT,
        };
        use windows::Win32::Foundation::{LPARAM,WPARAM};
        self.pressed = None;
        let Some(tracked) = &self.front else {return};
        let (win,r) = (tracked.window.window, tracked.rect);
        let hwnd=HWND(win as *mut _);
        if x<r.left || x>=r.right || y<r.top || y>r.top+130 || unsafe{GetForegroundWindow()}!=hwnd {return;}
        let mut result=0;
        let pos = ((y as u16 as u32)<<16)|(x as u16 as u32);
        unsafe {
            SendMessageTimeoutW(hwnd,WM_NCHITTEST,WPARAM(0),LPARAM(pos as isize),SMTO_ABORTIFHUNG,12,Some(&mut result));
        }
        // Some custom title bars return HTCLIENT for their close control.
        // Require a click on the actual foreground window, not an overlay.
        let custom = (result == HTCLIENT as usize || result == HTCAPTION as usize)
            && x >= r.right-58 && y < r.top+52;
        let close = result == HTCLOSE as usize || custom;
        if !close && result != HTMINBUTTON as usize {return;}
        let root = unsafe { GetAncestor(WindowFromPoint(windows::Win32::Foundation::POINT { x,y }),GA_ROOT) };
        if root != hwnd {return;}
        self.pressed=Some(Press { win, at:Instant::now(), close, image:frame(hwnd,r) });
    }

    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        self.pressed.take_if(|p| now.saturating_duration_since(p.at) > Duration::from_millis(950));
        let l = self.layer.as_mut()?;
        let duration = if l.closing { 0.31 } else { DURATION };
        let t = now.saturating_duration_since(l.start).as_secs_f32()/duration;
        if t >= 1.0 {
            self.layer = None;
            return None;
        }
        let (w,h) = (l.surface.max_w,l.surface.max_h);
        warp(&l.image, &mut l.surface, l.rect, l.tip, t);
        let opacity = if l.closing { 1.0 - smooth((t-0.32)/0.68) } else { 1.0-t.powi(5) };
        show_picture(l.hwnd, &l.surface, w, h, (247.0*opacity) as u8);
        if !unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(l.hwnd) }.as_bool() {
            unsafe { let _ = ShowWindow(l.hwnd,SW_SHOWNOACTIVATE); }
        }
        Some(now + Duration::from_millis(16))
    }
}

fn frame(hwnd:HWND,r:RECT)->Option<GdiTarget> {
    let (sw,sh)=crate::rest::Rest::screen_size();
    let (x,y)=(r.left.max(0),r.top.max(0));
    let (w,h)=(r.right.min(sw)-x,r.bottom.min(sh)-y);
    if w<96 || h<64 {return None}
    let k=(1100.0/w.max(h) as f32).min(1.0);
    let (iw,ih)=((w as f32*k) as i32,(h as f32*k) as i32);
    let image=GdiTarget::new(iw,ih)?;
    unsafe {
        if hwnd!=GetForegroundWindow() || IsIconic(hwnd).as_bool() {return None;}
        let dc=GetWindowDC(Some(hwnd));
        if dc.is_invalid() {return None;}
        let ok=StretchBlt(image.hdc,0,0,iw,ih,Some(dc),x-r.left,y-r.top,w,h,SRCCOPY).as_bool();
        let _=ReleaseDC(Some(hwnd),dc);
        let _=GdiFlush();
        if !ok || !std::slice::from_raw_parts(image.bits.cast::<u32>(),(iw*ih) as usize)
            .iter().step_by(67).any(|px| px & 0xffffff != 0) { return None; }
    }
    Some(image)
}

impl App {
    pub(crate) fn begin_window_motion(&mut self) {
        let minimized = PENDING.swap(0,Ordering::Relaxed);
        if !self.settings.sweep || !self.settings.dock || self.hud.is_some() || self.rest.is_some() {
            self.control.minimize = Motion::default();
            return;
        }
        let Some((tracked,closing)) = self.control.minimize.transition(minimized,Instant::now()) else {return};
        let win = tracked.window.window;
        let hwnd = HWND(win as *mut _);
        let (x,y,id) = self.minimize_target(&tracked.window);
        let mut rect = tracked.rect;
        let prior = self.control.minimize.pressed.take_if(|p| p.win == win)
            .filter(|p| p.at.elapsed() < Duration::from_millis(950)).and_then(|p| p.image);
        let pixels = if closing {prior} else {prior.or_else(|| frame(hwnd,rect))};
        let (sw,sh) = crate::rest::Rest::screen_size();
        rect.left = rect.left.max(0);
        rect.top = rect.top.max(0);
        rect.right = rect.right.min(sw);
        rect.bottom = rect.bottom.min(sh);
        let (w,h) = (rect.right-rect.left,rect.bottom-rect.top);
        if w < 96 || h < 64 || sw > 8192 || sh > 8192 { return; }
        // With no frame (e.g. keyboard close), use a compact app card. Never
        // flash a full-screen placeholder over the next foreground window.
        if pixels.is_none() {
            let (cx,cy) = ((rect.left+rect.right)/2,(rect.top+rect.bottom)/2);
            let half = (w/2).min(h*24/31).min((190.0*self.scale) as i32);
            let height = half * 31 / 48;
            rect = RECT {left:cx-half, right:cx+half, top:cy-height, bottom:cy+height};
        }
        let left = rect.left.min(x-24).max(0);
        let top = rect.top.min(y-24).max(0);
        let wide = rect.right.max(x+24).min(sw) - left;
        let high = rect.bottom.max(y+24).min(sh) - top;
        if wide <= 0 || high <= 0 || wide as i64 * high as i64 > 9_000_000 {return;}
        let Some(surface) = GdiTarget::new(wide, high) else { return };
        let image = if let Some(image)=pixels {
            image
        } else {
            // A custom title bar may have already surrendered its surface.
            let Some(mut image)=GdiTarget::new(480,310) else {return};
            let mut c=image.canvas(&mut self.fonts,0.0);
            c.fill_rect(0.0,0.0,480.0,310.0,0xff202436);
            c.fill_rect(0.0,0.0,480.0,24.0,0xff404861);
            for x in [14.0,25.0,36.0] { c.fill_circle(x,12.0,3.0,0xff99b3ff); }
            if let Some(Some(icon))=id.and_then(|id| self.program_icons.get(&(id,true))) {
                c.draw_picture(icon,200.0,115.0,80.0,80.0);
            } else {
                c.icon(crate::widgets::icon::WINDOW,240.0,155.0,72.0,self.palette.accent);
            }
            drop(c);
            image
        };
        let Some(layer) = own_window(w!("NimbusMinimize"),layer_proc,WS_EX_NOACTIVATE|WS_EX_TRANSPARENT,
            (left,top,wide,high)) else {return};
        let rect = RECT {left:rect.left-left, top:rect.top-top, right:rect.right-left, bottom:rect.bottom-top};
        self.control.minimize.layer = Some(Layer { hwnd:layer, start:Instant::now(), closing, image, surface, rect, tip:(x-left,y-top) });
        self.next_gamewatch=Instant::now();
    }
}

#[test]
#[ignore = "checks close animation against a temporary, transparent test window"]
fn native_close_event() {
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::Win32::Foundation::{LPARAM,WPARAM};
    crate::gfx::start_for_tests();
    let mut app=App::new(HWND::default(),crate::primary_work_area()).unwrap();
    app.settings.dock=true;
    app.settings.sweep=true;
    let hwnd=unsafe {CreateWindowExW(WS_EX_LAYERED|WS_EX_TRANSPARENT|WS_EX_NOACTIVATE,
        w!("Static"),w!("Close test"),WS_OVERLAPPEDWINDOW,80,80,520,320,
        None,None,None,None).unwrap()};
    unsafe {let _=ShowWindow(hwnd,SW_SHOWNOACTIVATE);}
    let id=hwnd.0 as isize;
    let window=OpenWindow { window:id,program:"test".to_owned(), title:"Close test".to_owned() };
    let motion=&mut app.control.minimize;
    motion.front=Some(Tracked { window,rect:RECT{left:80,top:80,right:600,bottom:400},seen:Instant::now() });
    motion.pressed=Some(Press { win:id, at:Instant::now(),close:true,image:None });
    assert!(motion.transition(0,Instant::now()).is_none(),"a click alone never closes the window");
    motion.track(None,true);
    assert!(motion.transition(0,Instant::now()).is_none(),"losing focus is not a close");
    unsafe { SendMessageW(hwnd,WM_CLOSE,Some(WPARAM(0)),Some(LPARAM(0))); }
    assert!(!unsafe { IsWindow(Some(hwnd)).as_bool() });
    app.begin_window_motion();
    let motion=&mut app.control.minimize;
    let layer=motion.layer.as_ref().expect("the destroyed window has an animation");
    assert!(layer.closing);
    let start=layer.start;
    assert!(motion.transition(0,start).is_none(),"no repeated animation");
    assert!(motion.tick(start+Duration::from_millis(320)).is_none());
    assert!(motion.layer.is_none());
}

#[test]
#[ignore = "creates a transparent test window and observes its own minimize event"]
fn native_minimize_event() {
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent};
    unsafe {
        let hook=SetWinEventHook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZESTART,
            None,Some(on_minimize),std::process::id(),0,WINEVENT_OUTOFCONTEXT);
        assert!(!hook.is_invalid());
        let hwnd=CreateWindowExW(WS_EX_LAYERED|WS_EX_TRANSPARENT|WS_EX_NOACTIVATE,
            w!("Static"),w!("Dock minimize test"),WS_OVERLAPPEDWINDOW,30,30,300,180,
            None,None,None,None).unwrap();
        let _=ShowWindow(hwnd,SW_SHOWNOACTIVATE);
        let _=ShowWindow(hwnd,SW_SHOWMINNOACTIVE);
        let start=Instant::now();
        while PENDING.load(Ordering::Relaxed)==0 && start.elapsed()<Duration::from_millis(800) {
            let mut msg=MSG::default();
            while PeekMessageW(&mut msg,None,0,0,PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let seen=PENDING.swap(0,Ordering::Relaxed);
        let _=DestroyWindow(hwnd);
        let _=UnhookWinEvent(hook);
        assert_eq!(seen,hwnd.0 as isize);
    }
}

#[cfg(test)]
pub(crate) fn sample_close(source: &GdiTarget, dir: &std::path::Path) {
    use crate::gfx::Picture;
    // Use the settings test scene as a stand-in for a normal application.
    let mut out = GdiTarget::new(720, 456).unwrap();
    let rect = RECT {left:135, top:13, right:636, bottom:377};
    for step in 0..=20 {
        let t = step as f32/20.0;
        warp(source, &mut out, rect, (218,412), t);
        let pixels = unsafe { std::slice::from_raw_parts_mut(out.bits, (720*456*4) as usize) };
        let alpha = 247.0*(1.0 - smooth((t-0.32)/0.68));
        for channel in pixels.iter_mut() { *channel = (*channel as f32*alpha/255.0) as u8; }
        if step==20 {assert!(pixels.iter().all(|v| *v==0));}
        std::fs::write(dir.join(format!("close-{step:02}.png")),Picture::snapshot(&out).unwrap()).unwrap();
    }
}

#[test]
fn minimize_pulls_the_base_into_the_icon_before_the_title_bar() {
    crate::gfx::start_for_tests();
    let src = GdiTarget::new(80,60).unwrap();
    let mut dst = GdiTarget::new(360,240).unwrap();
    let rect=RECT {left:10, top:8, right:250, bottom:168};
    let tip=(310,220);
    let span = |dst:&GdiTarget,row:usize| {
        let line=unsafe {std::slice::from_raw_parts(dst.bits.cast::<u32>().add(row*360),360)};
        line.iter().filter(|px| **px!=0).count()
    };
    warp(&src,&mut dst,rect,tip,0.0);
    assert_eq!(span(&dst,8),240);
    warp(&src,&mut dst,rect,tip,0.5);
    assert!(span(&dst,205)<span(&dst,116));
    warp(&src,&mut dst,rect,tip,1.0);
    assert_eq!(span(&dst,220),28);
    assert_eq!(span(&dst,30),0);
}

fn smooth(t:f32)->f32 {
    let t=t.clamp(0.0,1.0);
    t*t*(3.0-2.0*t)
}

// Lead with the bottom edge. The upper corners follow it down the same curve.
fn warp(image:&GdiTarget, output:&mut GdiTarget, rect:RECT, tip:(i32,i32), t:f32) {
    let (w,h)=(output.max_w as usize,output.max_h as usize);
    let (iw,ih)=(image.max_w as usize,image.max_h as usize);
    let src=unsafe { std::slice::from_raw_parts(image.bits.cast::<u32>(),iw*ih) };
    let dst=unsafe { std::slice::from_raw_parts_mut(output.bits.cast::<u32>(),w*h) };
    dst.fill(0);
    let tx=tip.0 as f32;
    let ty=tip.1 as f32;
    let top=rect.top as f32+(ty-12.0-rect.top as f32)*smooth((t-0.08)/0.92);
    let bottom=rect.bottom as f32+(ty+12.0-rect.bottom as f32)*smooth(t/0.64);
    let half=(rect.right-rect.left) as f32*0.5;
    let center=rect.left as f32+half;
    for y in (top.max(0.0) as usize)..(bottom as usize).min(h) {
        let v=((y as f32-top)/(bottom-top).max(1.0)).clamp(0.0,1.0);
        let q=smooth((t-0.42*(1.0-v))/0.58);
        let cx=center+(tx-center)*q;
        let r=half+(14.0-half)*q;
        let start=(cx-r).round().max(0.0) as usize;
        let end=((cx+r).round() as usize).min(w);
        if end<=start {continue;}
        let sy=((v*ih as f32) as usize).min(ih-1)*iw;
        let step=(iw<<16)/(end-start);
        for (i,px) in dst[y*w+start..y*w+end].iter_mut().enumerate() {
            *px=src[sy+((i*step)>>16)]|0xff000000;
        }
    }
}