//! 공유 중인 창 바로 위에 붙어 따라다니는 투명 창. 클릭은 그대로 아래 창으로 간다.
use super::draw::Canvas;
use crate::core::{now, board};
use std::cell::{Cell, RefCell};
use windows::Win32::{Foundation::{COLORREF, HWND, POINT, RECT, SIZE}, Graphics::{Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute}, Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION}}, UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*}};
use windows::core::w;

thread_local! {
    static WIN: Cell<HWND> = Cell::new(HWND::default());
    static TARGET: Cell<HWND> = Cell::new(HWND::default());
    static HIDDEN: Cell<bool> = const { Cell::new(false) };
    static SHOWN: Cell<bool> = const { Cell::new(false) };
    static DIRTY: Cell<bool> = const { Cell::new(false) };
    static RECT_: Cell<RECT> = Cell::new(RECT::default());
    static CANVAS: RefCell<Option<Canvas>> = const { RefCell::new(None) };
    static ERR: Cell<i32> = const { Cell::new(0) };
}
fn win() -> HWND {
    if WIN.get().is_invalid() {
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        WIN.set(unsafe { CreateWindowExW(ex, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 1, 1, None, None, None, None) }.unwrap_or_default());
    }
    WIN.get()
}
pub fn number() -> i64 { win().0 as i64 }
pub fn attach(id: i64) { TARGET.set(HWND(id as isize as *mut _)); RECT_.set(RECT::default()); follow(); paint() }
pub fn detach() { TARGET.set(HWND::default()); show(false); CANVAS.set(None) }
pub fn hidden() -> bool { HIDDEN.get() }
pub fn hide(h: bool) { HIDDEN.set(h); if !TARGET.get().is_invalid() { follow(); paint() } }
pub fn refresh() { DIRTY.set(true) }
/// 마지막으로 그림 창을 갱신하지 못한 오류 번호. 점검 결과에 적는다.
pub fn last_error() -> i32 { ERR.get() }

/// 공유 중인 창이 화면에 떠 있는지. 최소화되면 거짓이다.
pub fn present() -> bool { let t = TARGET.get(); t.is_invalid() || unsafe { IsWindowVisible(t).as_bool() && !IsIconic(t).as_bool() && !cloaked(t) } }

fn show(on: bool) { if SHOWN.get() != on { SHOWN.set(on); unsafe { let _ = ShowWindow(win(), if on { SW_SHOWNOACTIVATE } else { SW_HIDE }); } } }

/// 초당 60번쯤 부른다. 창 크기가 바뀌었으면 새 크기를 돌려준다.
pub fn step() -> Option<(f64, f64)> {
    if TARGET.get().is_invalid() { return None }
    let r = follow();
    if SHOWN.get() && (r.is_some() || DIRTY.get() || board(|s| s.animating(now()))) { paint() }
    r
}

/// 그림자를 뺀 실제 창 테두리. 캡처되는 범위와 같다.
pub fn bounds(h: HWND) -> Option<RECT> { let mut r = RECT::default(); unsafe { DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).ok()? } Some(r) }
/// 최소화하거나 되돌리는 동안에는 창이 잠깐 화면 밖 아주 먼 곳(-32000)에 작은 크기로 있다. 그 자리와 크기는 믿지 않는다.
fn parked(r: &RECT) -> bool { r.right <= -30000 || r.bottom <= -30000 }
pub fn cloaked(h: HWND) -> bool { let mut c = 0u32; unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut c).cast(), 4).is_ok() && c != 0 } }

fn follow() -> Option<(f64, f64)> {
    let (t, me) = (TARGET.get(), win());
    unsafe {
        let Some(r) = bounds(t).filter(|r| !parked(r) && !HIDDEN.get() && IsWindowVisible(t).as_bool() && !IsIconic(t).as_bool() && !cloaked(t) && r.right > r.left && r.bottom > r.top) else { show(false); return None };
        let old = RECT_.get(); let (w, h) = (r.right - r.left, r.bottom - r.top);
        // 다른 창이 차트를 가리면 그림도 같이 가려지도록 대상 창 바로 위에 끼운다
        let above = GetWindow(t, GW_HWNDPREV).ok();
        if r != old || above != Some(me) {
            let top = GetWindowLongPtrW(t, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            let after = match above { Some(a) if a != me => a, Some(_) => HWND_TOP, None => if top { HWND_TOPMOST } else { HWND_TOP } };
            let keep = if above == Some(me) { SWP_NOZORDER } else { SET_WINDOW_POS_FLAGS(0) };
            let _ = SetWindowPos(me, Some(after), r.left, r.top, w, h, SWP_NOACTIVATE | keep);
            RECT_.set(r);
        }
        show(true);
        let resized = (w, h) != (old.right - old.left, old.bottom - old.top);
        if resized { DIRTY.set(true) }
        resized.then_some((w as f64, h as f64))
    }
}

fn paint() {
    if !SHOWN.get() { return }
    DIRTY.set(false);
    let r = RECT_.get(); let (w, h) = ((r.right - r.left) as usize, (r.bottom - r.top) as usize);
    let k = unsafe { GetDpiForWindow(TARGET.get()) }.max(96) as f64 / 96.0;
    CANVAS.with_borrow_mut(|c| {
        if c.as_ref().is_none_or(|c| (c.w, c.h) != (w, h)) { *c = Canvas::scaled(w, h, k) }
        let Some(c) = c else { return };
        c.clear(); board(|s| c.draw(s, w as f64 / k, h as f64 / k, now()));
        let b = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let (p, z, o) = (POINT { x: r.left, y: r.top }, SIZE { cx: w as i32, cy: h as i32 }, POINT::default());
        ERR.set(unsafe { UpdateLayeredWindow(win(), None, Some(&p), Some(&z), Some(c.dc), Some(&o), COLORREF(0), Some(&b), ULW_ALPHA) }.err().map_or(0, |e| e.code().0));
    })
}
