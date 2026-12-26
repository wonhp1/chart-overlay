//! 공유 중인 창 바로 위에 붙어 따라다니는 투명 창. 클릭은 그대로 아래 창으로 간다.
use super::draw::Ctx;
use crate::core::{now, board};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained};
use objc2_app_kit::*;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGContext, CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSObject, NSPoint, NSRect, NSSize, NSString, ns_string};
use std::cell::{Cell, OnceCell};

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "COStageView"]
    struct StageView;
    impl StageView {
        #[unsafe(method(isFlipped))] fn flipped(&self) -> bool { true }
        #[unsafe(method(drawRect:))]
        fn draw(&self, _r: NSRect) {
            let (Some(g), z) = (NSGraphicsContext::currentContext(), self.bounds().size) else { return };
            let c: CFRetained<CGContext> = g.CGContext().into();
            board(|s| s.draw(Ctx(&*c as *const CGContext as *mut _), z.width, z.height, now()));
        }
    }
);

struct Overlay { win: Retained<NSWindow>, view: Retained<StageView>, target: Cell<u32>, tick: Cell<u32>, hidden: Cell<bool>, there: Cell<bool>, late: Cell<Option<NSSize>>, frame: Cell<NSRect> }
const ZERO: NSRect = NSRect { origin: NSPoint { x: 0.0, y: 0.0 }, size: NSSize { width: 0.0, height: 0.0 } };

impl Overlay {
    fn new(m: MainThreadMarker) -> Self {
        unsafe {
            let win = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(m), ZERO, NSWindowStyleMask::Borderless, NSBackingStoreType::Buffered, false);
            let view: Retained<StageView> = msg_send![StageView::alloc(m), initWithFrame: ZERO];
            view.setWantsLayer(true);
            win.setReleasedWhenClosed(false); win.setOpaque(false); win.setBackgroundColor(Some(&NSColor::clearColor())); win.setHasShadow(false);
            win.setIgnoresMouseEvents(true); win.setContentView(Some(&view));
            win.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::IgnoresCycle);
            Overlay { win, view, target: Cell::new(0), tick: Cell::new(0), hidden: Cell::new(false), there: Cell::new(false), late: Cell::new(None), frame: Cell::new(ZERO) }
        }
    }
    fn number(&self) -> isize { self.win.windowNumber() }
    fn attach(&self, id: u32) -> Option<NSSize> { self.target.set(id); self.frame.set(ZERO); self.follow() }
    fn detach(&self) { self.target.set(0); self.win.orderOut(None) }
    fn hidden(&self) -> bool { self.hidden.get() }
    fn hide(&self, h: bool) { self.hidden.set(h); if let Some(z) = self.follow() { self.late.set(Some(z)) } self.refresh() }
    fn refresh(&self) { self.view.setNeedsDisplay(true) }

    /// 초당 60번 부른다. 창 크기가 바뀌었으면 새 크기를 돌려준다.
    fn step(&self) -> Option<NSSize> {
        if self.target.get() == 0 { return None }
        self.tick.set(self.tick.get().wrapping_add(1));
        let r = self.late.take().or_else(|| if self.tick.get() % 2 == 0 { self.follow() } else { None });
        if self.win.isVisible() && board(|s| s.animating(now())) { self.refresh() }
        r
    }

    fn follow(&self) -> Option<NSSize> {
        if self.target.get() == 0 { return None }
        // 창 위치와 앞뒤 순서만 읽는다. 화면 기록 권한이 필요 없다.
        let all = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly, 0)?;
        let all: &NSArray<NSDictionary<NSString, NSObject>> = unsafe { &*(&*all as *const _ as *const _) };
        let int = |d: &NSDictionary<NSString, NSObject>, k: &NSString| d.objectForKey(k).and_then(|v| v.downcast::<NSNumber>().ok()).map_or(-1, |n| n.integerValue());
        let (number, me, target) = (ns_string!("kCGWindowNumber"), self.number(), self.target.get() as isize);
        let mut above = -1; let mut hit = None;
        for d in all.iter() { let n = int(&d, number); if n == target { hit = Some(d); break } above = n }
        self.there.set(hit.is_some()); if self.hidden.get() { hit = None }
        let mut r = ZERO;
        let ok = hit.as_ref().and_then(|d| d.objectForKey(ns_string!("kCGWindowBounds")))
            .is_some_and(|b| unsafe { CGRectMakeWithDictionaryRepresentation(Some(&*(&*b as *const NSObject as *const _)), &mut r) });
        if !ok { if self.win.isVisible() { self.win.orderOut(None) } return None }
        let old = self.frame.get(); let mut resized = None;
        if r != old {
            self.frame.set(r);
            let top = NSScreen::screens(self.win.mtm()).firstObject().map_or(0.0, |s| s.frame().origin.y + s.frame().size.height);
            self.win.setFrame_display(NSRect::new(NSPoint::new(r.origin.x, top - r.origin.y - r.size.height), r.size), true);
            if r.size != old.size { resized = Some(r.size) }
        }
        // 다른 창이 차트를 가리면 그림도 같이 가려지도록 대상 창 바로 위에 끼운다
        if !self.win.isVisible() || above != me {
            self.win.setLevel(int(&hit.unwrap(), ns_string!("kCGWindowLayer")).max(0));
            self.win.orderWindow_relativeTo(NSWindowOrderingMode::Above, target);
        }
        resized
    }
}

thread_local! { static OV: OnceCell<Overlay> = const { OnceCell::new() }; }
fn with<T>(f: impl FnOnce(&Overlay) -> T) -> T { OV.with(|o| f(o.get_or_init(|| Overlay::new(MainThreadMarker::new().unwrap())))) }
pub fn number() -> i64 { with(|o| o.number() as i64) }
pub fn attach(id: i64) { with(|o| { o.attach(id as u32); }) }
pub fn detach() { with(|o| o.detach()) }
/// 공유 중인 창이 화면에 떠 있는지. 최소화되면 거짓이다.
pub fn present() -> bool { with(|o| o.target.get() == 0 || o.there.get()) }
pub fn hidden() -> bool { with(|o| o.hidden()) }
pub fn hide(h: bool) { with(|o| o.hide(h)) }
pub fn refresh() { with(|o| o.refresh()) }
pub fn step() -> Option<(f64, f64)> { with(|o| o.step()).map(|z| (z.width, z.height)) }
