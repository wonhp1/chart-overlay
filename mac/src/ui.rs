//! 맥 조작 창, 메뉴, 단축키.
use crate::{ai, core::{self, AUTO, RATIO}, panel};
use super::{draw::Ctx, overlay};
use block2::RcBlock;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::{AnyObject, ProtocolObject, Sel}, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::{cell::OnceCell, ffi::c_void};

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "COController"]
    struct Controller;
    unsafe impl NSObjectProtocol for Controller {}
    unsafe impl NSApplicationDelegate for Controller {
        // 조작 창을 닫은 뒤 앱을 다시 열면 조작 창을 보여 준다
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _a: &NSApplication, _v: bool) -> bool { show(); true }
        #[unsafe(method(applicationWillTerminate:))]
        fn quit(&self, _n: &NSNotification) { core::quit() }
    }
    unsafe impl NSMenuDelegate for Controller {
        #[unsafe(method(menuNeedsUpdate:))] fn menu(&self, m: &NSMenu) { with(|a| a.fill(m)) }
    }
    impl Controller {
        #[unsafe(method(share:))] fn share(&self, _s: Option<&AnyObject>) { core::share() }
        #[unsafe(method(analyze:))] fn analyze(&self, _s: Option<&AnyObject>) { core::analyze() }
        #[unsafe(method(toggle:))] fn toggle(&self, _s: Option<&AnyObject>) { core::toggle() }
        #[unsafe(method(showHUD:))] fn show(&self, _s: Option<&AnyObject>) { show() }
        #[unsafe(method(setInterval:))] fn interval(&self, i: &NSMenuItem) { core::set_auto(i.tag() as i64) }
        #[unsafe(method(setRatio:))] fn ratio(&self, i: &NSMenuItem) { core::set_ratio(i.tag() as u32) }
        #[unsafe(method(setSound:))] fn sound(&self, _s: Option<&AnyObject>) { let on = !core::sound(); core::set_sound(on); if on { ring(true) } }
        #[unsafe(method(setGray:))] fn gray(&self, _s: Option<&AnyObject>) { core::set_gray(!core::gray()) }
        #[unsafe(method(records:))] fn records(&self, _s: Option<&AnyObject>) { if !panel::with(|p| p.open) { panel::act(panel::Act::Records) } show() }
        #[unsafe(method(setAi:))] fn ai(&self, i: &NSMenuItem) { core::set_ai(ai::ALL[i.tag() as usize]) }
        #[unsafe(method(setModel:))] fn model(&self, i: &NSMenuItem) { core::set_model(i.tag() as usize) }
        #[unsafe(method(setMode:))] fn mode(&self, i: &NSMenuItem) {
            core::set_api(i.tag() == 1)
        }
        #[unsafe(method(permissions:))] fn permissions(&self, _s: Option<&AnyObject>) { panel::permissions() }
        #[unsafe(method(askKey:))] fn key(&self, _s: Option<&AnyObject>) { ask_key() }
    }
);

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "COPanelView"]
    struct PanelView;
    impl PanelView {
        #[unsafe(method(isFlipped))] fn flipped(&self) -> bool { true }
        #[unsafe(method(acceptsFirstMouse:))] fn first(&self, _e: Option<&NSEvent>) -> bool { true }
        #[unsafe(method(drawRect:))]
        fn draw(&self, _r: NSRect) {
            let Some(g) = NSGraphicsContext::currentContext() else { return };
            let c: objc2_core_foundation::CFRetained<objc2_core_graphics::CGContext> = g.CGContext().into(); let c = Ctx(&*c as *const _ as *mut _); c.setup(); panel::draw(c, true);
        }
        // 빈 자리를 누르면 창을 끌어 옮긴다
        #[unsafe(method(mouseDown:))] fn down(&self, e: &NSEvent) { let p = self.at(e); match panel::hit(p.x, p.y) { Some(a) => panel::act(a), None => if let Some(w) = self.window() { w.performWindowDragWithEvent(e) } } }
        #[unsafe(method(mouseMoved:))] fn moved(&self, e: &NSEvent) { let p = self.at(e); panel::hover(Some((p.x, p.y))) }
        #[unsafe(method(mouseExited:))] fn exited(&self, _e: &NSEvent) { panel::hover(None) }
        #[unsafe(method(updateTrackingAreas))]
        fn track(&self) {
            for a in self.trackingAreas().iter() { self.removeTrackingArea(&a) }
            let o = NSTrackingAreaOptions::MouseMoved | NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::ActiveAlways | NSTrackingAreaOptions::InVisibleRect;
            let a = unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(<NSTrackingArea as objc2::AnyThread>::alloc(), self.bounds(), o, Some(self), None) }; self.addTrackingArea(&a); unsafe { let _: () = msg_send![super(self), updateTrackingAreas]; }
        }
    }
);
impl PanelView { fn at(&self, e: &NSEvent) -> NSPoint { self.convertPoint_fromView(e.locationInWindow(), None) } }

struct Hud { mtm: MainThreadMarker, ctl: Retained<Controller>, hud: Retained<NSPanel>, view: Retained<PanelView>, _item: Retained<NSStatusItem> }
thread_local! { static HUD: OnceCell<Hud> = const { OnceCell::new() }; }
fn with(f: impl FnOnce(&Hud)) { HUD.with(|a| if let Some(a) = a.get() { f(a) }) }
fn ns(s: &str) -> Retained<NSString> { NSString::from_str(s) }

pub fn say(s: &str) {
    if HUD.with(|h| h.get().is_none()) { println!("{:6.1}초  {s}", core::now()) }
    panel::say(s)
}
/// 받은 오류 원문. 개발할 때 터미널에서만 본다.
pub fn log(s: &str) { eprintln!("{s}") }
pub fn sharing(_on: bool) { redraw() }
pub fn show() { with(|h| h.hud.orderFrontRegardless()) }
pub fn hide() { with(|h| h.hud.orderOut(None)) }
/// 다시 그리고, 펼치거나 접었으면 위쪽을 고정한 채 창 크기를 맞춘다
pub fn redraw() {
    with(|h| {
        let (w, hh) = panel::size(); let f = h.hud.frame();
        if f.size.height != hh { let mut y = f.origin.y + f.size.height - hh; if let Some(s) = h.hud.screen() { y = y.max(s.visibleFrame().origin.y + 8.0) } h.hud.setFrame_display(NSRect::new(NSPoint::new(f.origin.x, y), NSSize::new(w, hh)), true); h.hud.invalidateShadow() }
        h.view.setNeedsDisplay(true); h.view.setAccessibilityLabel(Some(&ns(&panel::with(|p| format!("차트 오버레이. {}. 모든 기능은 메뉴 막대 아이콘에도 있습니다.", p.status)))));
    })
}
pub fn main_menu() { with(|h| { let m = NSMenu::new(h.mtm); h.fill(&m); h.drop(&m, 24.0, 40.0) }) }
pub fn auto_menu() {
    with(|h| { let m = NSMenu::new(h.mtm); for (t, v) in AUTO { h.add(&m, t, Some(sel!(setInterval:)), core::auto() == v, v as isize); } h.drop(&m, 180.0, 168.0 + panel::UP) })
}
/// 알림 소리. 매수는 높은 소리, 매도는 낮은 소리다.
pub fn ring(up: bool) { if let Some(s) = NSSound::soundNamed(&ns(if up { "Glass" } else { "Submarine" })) { s.stop(); s.play(); } }
/// 돌파를 늦게 알 때 내는 작은 소리. 진입 신호와 헷갈리지 않게 다른 소리다.
pub fn tick() { if let Some(s) = NSSound::soundNamed(&ns("Tink")) { s.stop(); s.play(); } }
pub fn open(what: &str) { let _ = std::process::Command::new("/usr/bin/open").arg(what).spawn(); }
/// careful 이면 엔터가 취소로 간다
pub fn confirm(title: &str, text: &str, yes: &str, careful: bool) -> bool {
    let a = NSAlert::new(MainThreadMarker::new().unwrap()); a.setMessageText(&ns(title)); a.setInformativeText(&ns(text)); for t in if careful { ["취소", yes] } else { [yes, "취소"] } { a.addButtonWithTitle(&ns(t)); } activate(); a.runModal() == if careful { NSAlertSecondButtonReturn } else { NSAlertFirstButtonReturn }
}
pub fn activate() { if let Some(m) = MainThreadMarker::new() { #[allow(deprecated)] NSApplication::sharedApplication(m).activateIgnoringOtherApps(true) } }
pub fn ask_key() {
    let m = MainThreadMarker::new().unwrap();
    let a = NSAlert::new(m);
    a.setMessageText(&ns("Anthropic API 키")); a.setInformativeText(&ns("이 맥의 키체인에 저장합니다. 저장하면 API 방식으로 바뀌고, 쓴 만큼 API 요금이 나갑니다. 비워 두고 저장하면 키를 지웁니다."));
    let f = NSSecureTextField::new(m); f.setFrameSize(NSSize::new(280.0, 24.0));
    a.setAccessoryView(Some(&f)); a.addButtonWithTitle(&ns("저장")); a.addButtonWithTitle(&ns("취소"));
    unsafe { let _: () = msg_send![&*a.window(), setInitialFirstResponder: &*f]; }
    activate();
    if a.runModal() == NSAlertFirstButtonReturn { core::save_key(&f.stringValue().to_string()) }
}

impl Hud {
    fn add(&self, m: &NSMenu, t: &str, s: Option<Sel>, on: bool, tag: isize) -> Retained<NSMenuItem> {
        unsafe {
            let i = NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(self.mtm), &ns(t), s, &ns(""));
            i.setTarget(Some(&self.ctl)); i.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff }); i.setTag(tag); m.addItem(&i); i
        }
    }
    fn drop(&self, m: &NSMenu, x: f64, y: f64) { m.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(x, y), Some(&self.view)); }
    fn fill(&self, m: &NSMenu) {
        m.removeAllItems();
        let add = |m: &NSMenu, t: &str, s: Option<Sel>, on: bool, tag: isize| self.add(m, t, s, on, tag);
        let line = || m.addItem(&NSMenuItem::separatorItem(self.mtm));
        add(m, if core::sharing() { "공유 중지" } else { "화면공유" }, Some(sel!(share:)), false, 0);
        if core::sharing() {
            add(m, "지금 분석  ⌥⇧A", Some(sel!(analyze:)), false, 0);
            add(m, if overlay::hidden() { "그림 보이기  ⌥⇧H" } else { "그림 숨기기  ⌥⇧H" }, Some(sel!(toggle:)), false, 0);
        }
        add(m, "조작 창 보이기", Some(sel!(showHUD:)), false, 0); add(m, "적중률 보기", Some(sel!(records:)), false, 0); line();
        add(m, "돌파 알림 소리", Some(sel!(setSound:)), core::sound(), 0);
        add(m, "회색 선 넘을 때도 알림", Some(sel!(setGray:)), core::gray(), 0);
        let q = NSMenu::new(self.mtm); for (t, v) in RATIO { add(&q, t, Some(sel!(setRatio:)), core::ratio() == v, v as isize); } add(m, "손익비 기준", None, false, 0).setSubmenu(Some(&q));
        let q = NSMenu::new(self.mtm); for (t, v) in AUTO { add(&q, t, Some(sel!(setInterval:)), core::auto() == v, v as isize); } add(m, "다시 분석하는 때", None, false, 0).setSubmenu(Some(&q));
        let s = NSMenu::new(self.mtm); for (i, a) in ai::ALL.iter().enumerate() { add(&s, a.name(), Some(sel!(setAi:)), core::ai() == *a, i as isize); } add(m, "분석 AI", None, false, 0).setSubmenu(Some(&s));
        let e = NSMenu::new(self.mtm);
        add(&e, "내 구독으로 로그인", Some(sel!(setMode:)), !core::uses_api(), 0); add(&e, "API 키", Some(sel!(setMode:)), core::uses_api(), 1); add(&e, "API 키 넣기", Some(sel!(askKey:)), false, 0);
        if core::ai() == ai::Ai::Claude { add(m, "연결 방식", None, false, 0).setSubmenu(Some(&e)); }
        let s = NSMenu::new(self.mtm);
        for (i, (t, v)) in core::ai().models().iter().enumerate() { add(&s, t, Some(sel!(setModel:)), core::model() == *v, i as isize); }
        add(m, "모델", None, false, 0).setSubmenu(Some(&s)); line();
        add(m, "권한 허용 방법", Some(sel!(permissions:)), false, 0);
        unsafe { add(m, "종료", Some(sel!(terminate:)), false, 0).setTarget(Some(&NSApplication::sharedApplication(self.mtm))) }
    }
}

pub fn timer(sec: f64, f: impl Fn() + 'static) {
    let b = RcBlock::new(move |_: std::ptr::NonNull<NSTimer>| f());
    unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&NSTimer::timerWithTimeInterval_repeats_block(sec, true, &b), NSRunLoopCommonModes) }
}

pub fn run() {
    let mtm = MainThreadMarker::new().unwrap();
    let nsapp = NSApplication::sharedApplication(mtm);
    nsapp.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let ctl: Retained<Controller> = unsafe { msg_send![Controller::alloc(mtm), init] };
    nsapp.setDelegate(Some(ProtocolObject::from_ref(&*ctl)));
    let (w, h) = panel::size(); let size = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h));
    let hud = NSPanel::initWithContentRect_styleMask_backing_defer(NSPanel::alloc(mtm), size, NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel, NSBackingStoreType::Buffered, false);
    let view: Retained<PanelView> = unsafe { msg_send![PanelView::alloc(mtm), initWithFrame: size] };
    unsafe { hud.setReleasedWhenClosed(false) }
    hud.setTitle(&ns("차트 오버레이")); hud.setLevel(NSFloatingWindowLevel); hud.setHidesOnDeactivate(false); hud.setOpaque(false); hud.setBackgroundColor(Some(&NSColor::clearColor())); hud.setHasShadow(true);
    hud.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary); hud.setContentView(Some(&view));
    if let Some(s) = NSScreen::mainScreen(mtm) { let f = s.visibleFrame(); hud.setFrameTopLeftPoint(NSPoint::new(f.origin.x + f.size.width - w - 24.0, f.origin.y + f.size.height - 24.0)) }
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSSquareStatusItemLength);
    if let Some(b) = item.button(mtm) { b.setImage(NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns("chart.line.uptrend.xyaxis"), Some(&ns("차트 오버레이"))).as_deref()) }
    let menu = NSMenu::new(mtm); menu.setDelegate(Some(ProtocolObject::from_ref(&*ctl))); item.setMenu(Some(&menu));
    hud.orderFrontRegardless();
    HUD.with(|c| { let _ = c.set(Hud { mtm, ctl, hud, view, _item: item }); });
    super::moved(); core::open_records(); core::start(); panel::check();
    timer(1.0 / 60.0, core::step);
    hotkeys();
    nsapp.run();
}

// 전역 단축키 ⌥⇧A, ⌥⇧H
#[repr(C)] #[derive(Default)] struct HotKeyID { sig: u32, id: u32 }
#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(t: *mut c_void, f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32, n: usize, spec: *const [u32; 2], me: *mut c_void, out: *mut c_void) -> i32;
    fn RegisterEventHotKey(code: u32, mods: u32, id: HotKeyID, t: *mut c_void, opt: u32, out: *mut *mut c_void) -> i32;
    fn GetEventParameter(e: *mut c_void, name: u32, ty: u32, at: *mut c_void, size: usize, asz: *mut c_void, out: *mut HotKeyID) -> i32;
}
extern "C" fn pressed(_h: *mut c_void, e: *mut c_void, _u: *mut c_void) -> i32 {
    let mut id = HotKeyID::default();
    unsafe { GetEventParameter(e, u32::from_be_bytes(*b"----"), u32::from_be_bytes(*b"hkid"), std::ptr::null_mut(), size_of::<HotKeyID>(), std::ptr::null_mut(), &mut id) };
    if id.id == 1 { core::analyze() } else { core::toggle() } 0
}
fn hotkeys() {
    unsafe {
        let t = GetApplicationEventTarget(); let sig = u32::from_be_bytes(*b"CHOR");
        InstallEventHandler(t, pressed, 1, &[u32::from_be_bytes(*b"keyb"), 5], std::ptr::null_mut(), std::ptr::null_mut());
        for (id, code) in [(1, 0u32), (2, 4)] { let mut r = std::ptr::null_mut(); RegisterEventHotKey(code, 0x0800 | 0x0200, HotKeyID { sig, id }, t, 0, &mut r); }
    }
}
