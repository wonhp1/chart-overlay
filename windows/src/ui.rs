//! 윈도우 조작 창, 알림 영역 아이콘, 메뉴, 단축키.
use super::{capture, check, draw::Canvas, overlay, settings, wide};
use crate::{ai, core::{self, AUTO as TIMES, RATIO}, panel};
use std::{cell::{Cell, RefCell}, sync::atomic::{AtomicIsize, Ordering}};
use windows::{Win32::{Foundation::*, Graphics::{Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute}, Gdi::*}, Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT}, System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW}, UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*}}, core::{BOOL, PCWSTR, w}};

/// windows 크레이트의 다른 묶음에 있는 값
const WM_MOUSELEAVE: u32 = 0x02A3;
const RUN: u32 = WM_APP + 1; const TRAY: u32 = WM_APP + 2;
const SHARE: usize = 1; const ANALYZE: usize = 2; const TOGGLE: usize = 4; const SHOW: usize = 5; const CLI: usize = 6; const API: usize = 7; const KEY: usize = 8; const CHECK: usize = 9; const QUIT: usize = 10;
const KEY_OK: usize = 11; const KEY_NO: usize = 2; const SOUND: usize = 12; const RECORDS: usize = 13; const PALE: usize = 14; const ALLOW: usize = 15; const AI: usize = 20; const MODEL: usize = 100; const GAP: usize = 200; const LIMIT: usize = 300; const WINDOW: usize = 1000;
static HUD: AtomicIsize = AtomicIsize::new(0);
type Job = Box<dyn FnOnce() + Send>;

thread_local! {
    static FACE: RefCell<Option<Canvas>> = const { RefCell::new(None) };
    static INSIDE: Cell<bool> = const { Cell::new(false) };
    static LIST: RefCell<Vec<isize>> = const { RefCell::new(vec![]) };
    static KEYBOX: Cell<(HWND, HWND)> = Cell::new((HWND::default(), HWND::default()));
}
pub fn window() -> isize { HUD.load(Ordering::SeqCst) }
fn hud() -> HWND { HWND(HUD.load(Ordering::SeqCst) as *mut _) }

/// 메인 스레드에서 실행한다
pub fn on_main(f: impl FnOnce() + Send + 'static) {
    let p = Box::into_raw(Box::new(Box::new(f) as Job));
    if unsafe { PostMessageW(Some(hud()), RUN, WPARAM(0), LPARAM(p as isize)) }.is_err() { drop(unsafe { Box::from_raw(p) }) }
}
pub fn say(s: &str) { check::note(s); panel::say(s) }
/// 받은 오류 원문. 점검 결과에만 적는다.
pub fn log(s: &str) { check::note(&s.chars().take(200).collect::<String>()) }
pub fn sharing(_on: bool) { redraw() }
/// 다시 그리고, 펼치거나 접었으면 창 크기를 맞춘다
pub fn redraw() {
    let h = hud(); if h.is_invalid() { return }
    unsafe {
        let (k, (w, hh)) = (dpi(h), panel::size()); let (w, hh) = ((w * k).round() as i32, (hh * k).round() as i32);
        let mut r = RECT::default(); let _ = GetWindowRect(h, &mut r);
        if (r.right - r.left, r.bottom - r.top) != (w, hh) {
            let mut a = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() }; let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut a);
            let y = r.top.min(a.rcWork.bottom - hh - 8).max(a.rcWork.top); let _ = SetWindowPos(h, None, r.left, y, w, hh, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let _ = InvalidateRect(Some(h), None, false);
    }
}
fn paint(h: HWND) {
    unsafe {
        let mut p = PAINTSTRUCT::default(); let dc = BeginPaint(h, &mut p); let mut r = RECT::default(); let _ = GetClientRect(h, &mut r); let (w, hh) = (r.right.max(1) as usize, r.bottom.max(1) as usize);
        FACE.with_borrow_mut(|c| { if c.as_ref().is_none_or(|c| (c.w, c.h) != (w, hh)) { *c = Canvas::scaled(w, hh, dpi(h)) } if let Some(c) = c { c.clear(); c.paint(|g| panel::draw(g, false)); let _ = BitBlt(dc, 0, 0, w as i32, hh as i32, Some(c.dc), 0, 0, SRCCOPY); } });
        let _ = EndPaint(h, &p);
    }
}
fn spot(h: HWND, lp: LPARAM) -> (f64, f64) { let k = dpi(h); ((lp.0 & 0xffff) as i16 as f64 / k, ((lp.0 >> 16) & 0xffff) as i16 as f64 / k) }
/// 조작 창 안의 자리를 화면 자리로
fn place(x: f64, y: f64) -> (i32, i32) { let k = dpi(hud()); let mut r = RECT::default(); unsafe { let _ = GetWindowRect(hud(), &mut r); } (r.left + (x * k) as i32, r.top + (y * k) as i32) }
/// 알림 소리. 매수와 매도가 서로 다른 소리다.
pub fn ring(up: bool) { unsafe { let _ = PlaySoundW(if up { w!("SystemExclamation") } else { w!("SystemHand") }, None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT); } }
/// 돌파를 늦게 알 때 내는 소리. 진입 신호와 헷갈리지 않게 다른 소리다.
pub fn tick() { unsafe { let _ = PlaySoundW(w!("SystemAsterisk"), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT); } }
pub fn open(what: &str) { let t = wide(what); unsafe { ShellExecuteW(None, w!("open"), PCWSTR(t.as_ptr()), None, None, SW_SHOWNORMAL); } }
/// careful 이면 엔터가 취소로 간다
pub fn confirm(title: &str, text: &str, yes: &str, careful: bool) -> bool { let t = wide(&format!("{title}\n\n{text}\n\n{}", if careful { format!("{yes}: 확인을 누르세요.") } else { "계속하려면 확인을 누르세요.".into() })); unsafe { MessageBoxW(Some(hud()), PCWSTR(t.as_ptr()), w!("차트 오버레이"), MB_OKCANCEL | MB_ICONWARNING | if careful { MB_DEFBUTTON2 } else { MB_DEFBUTTON1 }) == IDOK } }
pub fn hide() { unsafe { let _ = ShowWindow(hud(), SW_HIDE); } }

unsafe extern "system" fn each(h: HWND, _: LPARAM) -> BOOL {
    unsafe {
        let mut pid = 0; GetWindowThreadProcessId(h, Some(&mut pid));
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && !overlay::cloaked(h) && ex & WS_EX_TOOLWINDOW.0 == 0 && pid != std::process::id() && GetWindowTextLengthW(h) > 0 { LIST.with_borrow_mut(|l| l.push(h.0 as isize)) }
        true.into()
    }
}
fn title(h: isize) -> String { let mut b = [0u16; 256]; let n = unsafe { GetWindowTextW(HWND(h as *mut _), &mut b) }; String::from_utf16_lossy(&b[..n.max(0) as usize]) }

/// 열려 있는 창 목록을 보여 주고 고른 창을 공유한다
pub fn pick_window() {
    LIST.with_borrow_mut(|l| l.clear());
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(0));
        let m = CreatePopupMenu().unwrap_or_default(); let l = LIST.with_borrow(|l| l.clone());
        item(m, 0, "차트가 있는 창을 고르세요", false, false);
        for (i, h) in l.iter().enumerate().take(60) { let t: String = title(*h).chars().take(60).collect(); item(m, WINDOW + i, &t.replace('&', "&&"), false, true) }
        if l.is_empty() { item(m, 0, "열린 창이 없습니다", false, false) }
        let (x, y) = place(18.0, 134.0 + panel::UP); popup(m, x, y);
    }
}
fn item(m: HMENU, id: usize, t: &str, on: bool, enabled: bool) { let t = wide(t); let f = MF_STRING | if on { MF_CHECKED } else { MF_UNCHECKED } | if enabled { MF_ENABLED } else { MF_GRAYED }; unsafe { let _ = AppendMenuW(m, f, id, PCWSTR(t.as_ptr())); } }
fn popup(m: HMENU, x: i32, y: i32) {
    unsafe {
        let _ = SetForegroundWindow(hud());     // 이렇게 해야 바깥을 눌렀을 때 메뉴가 닫힌다
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN, x, y, None, hud(), None).0 as usize;
        let _ = DestroyMenu(m); if id != 0 { command(id) }
    }
}
pub fn auto_menu() { unsafe { let m = CreatePopupMenu().unwrap_or_default(); for (i, (t, v)) in TIMES.iter().enumerate() { item(m, GAP + i, t, core::auto() == *v, true) } let (x, y) = place(180.0, 168.0 + panel::UP); popup(m, x, y) } }
pub fn main_menu() { let (x, y) = place(panel::W - 64.0, 38.0); menu(x, y) }
fn menu(x: i32, y: i32) {
    unsafe {
        let m = CreatePopupMenu().unwrap_or_default(); let line = |m| { let _ = AppendMenuW(m, MF_SEPARATOR, 0, None); };
        item(m, SHARE, if core::sharing() { "공유 중지" } else { "화면공유" }, false, true);
        if core::sharing() { item(m, ANALYZE, "지금 분석\tCtrl+Alt+A", false, true); item(m, TOGGLE, if overlay::hidden() { "그림 보이기\tCtrl+Alt+H" } else { "그림 숨기기\tCtrl+Alt+H" }, false, true) }
        item(m, SHOW, "조작 창 보이기", false, true); item(m, RECORDS, "적중률 보기", false, true); line(m);
        item(m, SOUND, "돌파 알림 소리", core::sound(), true); item(m, PALE, "회색 선 넘을 때도 알림", core::gray(), true); for (i, (t, v)) in RATIO.iter().enumerate() { item(m, LIMIT + i, &format!("손익비 {t}"), core::ratio() == *v, true) } line(m);
        for (i, a) in ai::ALL.iter().enumerate() { item(m, AI + i, &format!("{}로 분석", if *a == ai::Ai::Claude { "Claude" } else { a.name() }), core::ai() == *a, true) } line(m);
        if core::ai() == ai::Ai::Claude { item(m, CLI, "내 구독으로 연결", !core::uses_api(), true); item(m, API, "API 키로 연결", core::uses_api(), true); item(m, KEY, "API 키 넣기", false, true); line(m) }
        for (i, (t, v)) in core::ai().models().iter().enumerate() { item(m, MODEL + i, t, core::model() == *v, true) }
        line(m); item(m, ALLOW, "권한 허용 방법", false, true); item(m, CHECK, "점검하고 결과 저장", false, true); item(m, QUIT, "종료", false, true);
        popup(m, x, y);
    }
}
fn command(id: usize) {
    match id {
        SHARE => core::share(), ANALYZE => core::analyze(), TOGGLE => core::toggle(),
        SHOW => show(),
        CLI => core::set_api(false), API => core::set_api(true), KEY => ask_key(), CHECK => check::run(),
        QUIT => unsafe { let _ = DestroyWindow(hud()); },
        SOUND => { let on = !core::sound(); core::set_sound(on); if on { ring(true) } }
        ALLOW => panel::permissions(),
        PALE => core::set_gray(!core::gray()),
        RECORDS => { if !panel::with(|p| p.open) { panel::act(panel::Act::Records) } show() }
        i if i >= WINDOW => if let Some(h) = LIST.with_borrow(|l| l.get(i - WINDOW).copied()) { say("화면을 여는 중"); capture::start(h) },
        i if (GAP..GAP + TIMES.len()).contains(&i) => core::set_auto(TIMES[i - GAP].1),
        i if (LIMIT..LIMIT + RATIO.len()).contains(&i) => core::set_ratio(RATIO[i - LIMIT].1),
        i if (AI..AI + ai::ALL.len()).contains(&i) => core::set_ai(ai::ALL[i - AI]),
        i if (MODEL..MODEL + core::ai().models().len()).contains(&i) => core::set_model(i - MODEL),
        _ => {}
    }
}

pub fn show() { unsafe { let _ = ShowWindow(hud(), SW_SHOW); let _ = SetForegroundWindow(hud()); } }
fn dpi(h: HWND) -> f64 { unsafe { GetDpiForWindow(h) }.max(96) as f64 / 96.0 }
fn child(parent: HWND, class: PCWSTR, text: &str, style: u32, id: usize, r: (i32, i32, i32, i32), font: HFONT) -> HWND {
    let k = dpi(parent); let s = |v: i32| (v as f64 * k) as i32; let t = wide(text);
    unsafe {
        let h = CreateWindowExW(WINDOW_EX_STYLE(0), class, PCWSTR(t.as_ptr()), WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style), s(r.0), s(r.1), s(r.2), s(r.3), Some(parent), Some(HMENU(id as *mut _)), None, None).unwrap_or_default();
        SendMessageW(h, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1))); h
    }
}
fn font(k: f64) -> HFONT { unsafe { CreateFontW((-12.0 * k) as i32, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Malgun Gothic")) } }
fn size_to(h: HWND, w: i32, hh: i32) {
    unsafe {
        let k = dpi(h); let mut r = RECT { left: 0, top: 0, right: (w as f64 * k) as i32, bottom: (hh as f64 * k) as i32 };
        let _ = AdjustWindowRectExForDpi(&mut r, WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32), false, WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32), (k * 96.0) as u32);
        let (w, hh) = (r.right - r.left, r.bottom - r.top); let mut a = RECT::default(); let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut a).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let (x, y) = ((a.left + a.right - w) / 2, (a.top + a.bottom - hh) / 2);
        let _ = SetWindowPos(h, None, x, y, w, hh, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

pub fn ask_key() {
    unsafe {
        let old = KEYBOX.get().0; if !old.is_invalid() && IsWindow(Some(old)).as_bool() { let _ = SetForegroundWindow(old); return }
        let Ok(h) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_DLGMODALFRAME, w!("ChartOverlayHud"), w!("Anthropic API 키"), WS_POPUP | WS_CAPTION | WS_SYSMENU, 0, 0, 10, 10, None, None, Some(GetModuleHandleW(None).unwrap_or_default().into()), None) else { return };
        size_to(h, 340, 138); let f = font(dpi(h));
        child(h, w!("STATIC"), "저장하면 API 방식으로 바뀌고, 쓴 만큼 API 요금이 나갑니다. 키는 이 PC에만 저장합니다. 비우면 지웁니다.", 0, 0, (14, 10, 312, 40), f);
        let e = child(h, w!("EDIT"), "", (WS_BORDER | WS_TABSTOP).0 | (ES_PASSWORD | ES_AUTOHSCROLL) as u32, 0, (14, 58, 312, 24), f);
        child(h, w!("BUTTON"), "저장", WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32, KEY_OK, (166, 96, 76, 28), f);
        child(h, w!("BUTTON"), "취소", WS_TABSTOP.0, KEY_NO, (250, 96, 76, 28), f);
        KEYBOX.set((h, e)); let _ = ShowWindow(h, SW_SHOW); let _ = SetFocus(Some(e));
    }
}
fn close_key(save: bool) {
    let (h, e) = KEYBOX.replace(Default::default());
    let mut b = [0u16; 512]; let n = unsafe { GetWindowTextW(e, &mut b) }.max(0) as usize;
    unsafe { let _ = DestroyWindow(h); }
    if save { core::save_key(&String::from_utf16_lossy(&b[..n])) }
}

fn tray(add: bool) {
    unsafe {
        let mut d = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hud(), uID: 1, uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP, uCallbackMessage: TRAY, hIcon: icon(), ..Default::default() };
        for (a, b) in d.szTip.iter_mut().zip(wide("차트 오버레이")) { *a = b }
        let _ = Shell_NotifyIconW(if add { NIM_ADD } else { NIM_DELETE }, &d);
    }
}
fn icon() -> HICON { unsafe { let m = GetModuleHandleW(None).unwrap_or_default(); LoadIconW(Some(m.into()), PCWSTR(1 as *const u16)).or_else(|_| LoadIconW(None, IDI_APPLICATION)).unwrap_or_default() } }

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let main = h == hud();
    match msg {
        RUN => { let f = unsafe { Box::from_raw(lp.0 as *mut Job) }; f(); LRESULT(0) }
        WM_TIMER if main => { core::step(); LRESULT(0) }
        WM_HOTKEY => { if wp.0 == 1 { core::analyze() } else { core::toggle() } LRESULT(0) }
        TRAY => { if matches!(lp.0 as u32, WM_RBUTTONUP | WM_LBUTTONUP) { let mut p = POINT::default(); unsafe { let _ = GetCursorPos(&mut p); } menu(p.x, p.y) } LRESULT(0) }
        WM_COMMAND if !main => { match wp.0 & 0xffff { KEY_OK | 1 => close_key(true), KEY_NO => close_key(false), _ => {} } LRESULT(0) }
        WM_PAINT if main => { paint(h); LRESULT(0) }
        WM_ERASEBKGND if main => LRESULT(1),
        // 빈 자리를 누르면 제목 줄을 누른 것처럼 창을 끌어 옮긴다
        WM_LBUTTONDOWN if main => { let (x, y) = spot(h, lp); match panel::hit(x, y) { Some(a) => panel::act(a), None => unsafe { let _ = ReleaseCapture(); SendMessageW(h, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), None); } } LRESULT(0) }
        WM_MOUSEMOVE if main => { if !INSIDE.replace(true) { let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 }; unsafe { let _ = TrackMouseEvent(&mut t); } } panel::hover(Some(spot(h, lp))); LRESULT(0) }
        WM_MOUSELEAVE if main => { INSIDE.set(false); panel::hover(None); LRESULT(0) }
        WM_DPICHANGED if main => { redraw(); LRESULT(0) }
        WM_CTLCOLORSTATIC => unsafe { SetBkMode(HDC(wp.0 as *mut _), TRANSPARENT); LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize) },
        WM_CLOSE if main => { unsafe { let _ = ShowWindow(h, SW_HIDE); } LRESULT(0) }     // 닫아도 알림 영역에 남는다
        WM_CLOSE => { close_key(false); LRESULT(0) }
        WM_DESTROY if main => { core::quit(); tray(false); unsafe { PostQuitMessage(0) } LRESULT(0) }
        _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}

fn create() -> HWND {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let inst = GetModuleHandleW(None).unwrap_or_default();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: w!("ChartOverlayHud"), hbrBackground: GetSysColorBrush(COLOR_WINDOW), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), hIcon: icon(), ..Default::default() });
        let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("ChartOverlayHud"), w!("차트 오버레이"), WS_POPUP, 0, 0, 10, 10, None, None, Some(inst.into()), None).expect("조작 창");
        let v = DWMWCP_ROUND.0; let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const v).cast(), 4);      // 윈도우 10 에서는 무시된다
        HUD.store(h.0 as isize, Ordering::SeqCst); h
    }
}
fn pump() {
    unsafe {
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let k = KEYBOX.get().0; if !k.is_invalid() && IsDialogMessageW(k, &m).as_bool() { continue }
            let _ = TranslateMessage(&m); DispatchMessageW(&m);
        }
    }
}

pub fn run() {
    unsafe {
        let _one = CreateMutexW(None, false, w!("ChartOverlaySingleInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS { MessageBoxW(None, w!("이미 켜져 있습니다. 알림 영역의 아이콘을 확인해 주세요."), w!("차트 오버레이"), MB_OK | MB_ICONINFORMATION); return }
        std::panic::set_hook(Box::new(|i| { let _ = std::fs::write(settings::dir().join("crash.txt"), format!("{} {i}", env!("CARGO_PKG_VERSION"))); }));
        let h = create(); let mut a = RECT::default(); let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut a).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let _ = SetWindowPos(h, None, a.right - (panel::W * dpi(h)) as i32 - 24, a.top + 24, 10, 10, SWP_NOZORDER | SWP_NOACTIVATE); redraw();
        tray(true); let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        let mods = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT; let _ = RegisterHotKey(Some(h), 1, mods, 'A' as u32); let _ = RegisterHotKey(Some(h), 2, mods, 'H' as u32);
        SetTimer(Some(h), 1, 15, None); core::open_records(); core::start(); panel::check(); pump();
    }
}

pub fn test_loop(f: impl FnOnce()) { let h = create(); unsafe { SetTimer(Some(h), 1, 15, None); } f(); pump() }
