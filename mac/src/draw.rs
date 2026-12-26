//! Core Graphics 와 글자 그리기를 얇게 감싼다.
use objc2::{msg_send, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSColor, NSFont, NSFontAttributeName, NSForegroundColorAttributeName, NSStringDrawing};
use objc2_foundation::{NSDictionary, NSPoint, NSSize, NSString};
use crate::{geom::{Face, P, R, Rgb}, board::Board};
use objc2_app_kit::NSGraphicsContext;
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext};
use std::{cell::RefCell, collections::HashMap, ffi::c_void};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGContextSaveGState(c: *mut c_void); fn CGContextRestoreGState(c: *mut c_void);
    fn CGContextSetAlpha(c: *mut c_void, a: f64); fn CGContextTranslateCTM(c: *mut c_void, x: f64, y: f64); fn CGContextScaleCTM(c: *mut c_void, x: f64, y: f64); fn CGContextClipToRect(c: *mut c_void, r: R);
    fn CGContextSetRGBStrokeColor(c: *mut c_void, r: f64, g: f64, b: f64, a: f64); fn CGContextSetRGBFillColor(c: *mut c_void, r: f64, g: f64, b: f64, a: f64);
    fn CGContextSetLineWidth(c: *mut c_void, w: f64); fn CGContextSetLineCap(c: *mut c_void, v: i32); fn CGContextSetLineJoin(c: *mut c_void, v: i32);
    fn CGContextSetLineDash(c: *mut c_void, ph: f64, l: *const f64, n: usize);
    fn CGContextAddLines(c: *mut c_void, p: *const P, n: usize); fn CGContextClosePath(c: *mut c_void); fn CGContextBeginPath(c: *mut c_void);
    fn CGContextStrokePath(c: *mut c_void); fn CGContextFillPath(c: *mut c_void);
    fn CGContextStrokeEllipseInRect(c: *mut c_void, r: R); fn CGContextFillEllipseInRect(c: *mut c_void, r: R);
    fn CGContextAddArcToPoint(c: *mut c_void, x1: f64, y1: f64, x2: f64, y2: f64, r: f64); fn CGContextMoveToPoint(c: *mut c_void, x: f64, y: f64);
}

#[derive(Clone, Copy)] pub struct Ctx(pub *mut c_void);
impl Ctx {
    pub fn setup(self) { unsafe { CGContextSetLineCap(self.0, 1); CGContextSetLineJoin(self.0, 1) } }
    pub fn layer(self, a: f64, f: impl FnOnce()) { unsafe { CGContextSaveGState(self.0); CGContextSetAlpha(self.0, a) } f(); unsafe { CGContextRestoreGState(self.0) } }
    /// r 안에만, k 배 크기로 그린다. 안에서는 r 의 왼쪽 위가 원점이다.
    pub fn within(self, r: R, k: f64, f: impl FnOnce()) { unsafe { CGContextSaveGState(self.0); CGContextClipToRect(self.0, r); CGContextTranslateCTM(self.0, r.x, r.y); CGContextScaleCTM(self.0, k, k) } f(); unsafe { CGContextRestoreGState(self.0) } }
    pub fn shift(self, x: f64, y: f64) { unsafe { CGContextTranslateCTM(self.0, x, y) } }
    fn pen(self, c: Rgb, a: f64, w: f64) { unsafe { CGContextSetRGBStrokeColor(self.0, c.0, c.1, c.2, a); CGContextSetLineWidth(self.0, w) } }
    fn ink(self, c: Rgb, a: f64) { unsafe { CGContextSetRGBFillColor(self.0, c.0, c.1, c.2, a) } }
    /// 밝은 차트에서도 보이도록 어두운 테두리를 먼저 깐다
    pub fn line(self, p: &[P], c: Rgb, a: f64, w: f64, dash: &[f64]) {
        if p.len() < 2 { return }
        unsafe {
            CGContextSetLineDash(self.0, 0.0, dash.as_ptr(), dash.len());
            self.pen((0.0, 0.0, 0.0), 0.28 * a, w + 1.5); CGContextAddLines(self.0, p.as_ptr(), p.len()); CGContextStrokePath(self.0);
            self.pen(c, a, w); CGContextAddLines(self.0, p.as_ptr(), p.len()); CGContextStrokePath(self.0);
            CGContextSetLineDash(self.0, 0.0, std::ptr::null(), 0);
        }
    }
    pub fn ring(self, p: P, r: f64, c: Rgb, a: f64, w: f64) { self.pen(c, a, w); unsafe { CGContextStrokeEllipseInRect(self.0, R { x: p.x - r, y: p.y - r, w: 2.0 * r, h: 2.0 * r }) } }
    pub fn disc(self, p: P, r: f64, c: Rgb, a: f64) { self.ink(c, a); unsafe { CGContextFillEllipseInRect(self.0, R { x: p.x - r, y: p.y - r, w: 2.0 * r, h: 2.0 * r }) } }
    pub fn pill(self, r: R, rad: f64, c: Rgb, a: f64) {
        self.ink(c, a);
        let (x2, y2) = (r.x + r.w, r.y + r.h);
        unsafe {
            CGContextBeginPath(self.0); CGContextMoveToPoint(self.0, r.x + rad, r.y);
            CGContextAddArcToPoint(self.0, x2, r.y, x2, y2, rad); CGContextAddArcToPoint(self.0, x2, y2, r.x, y2, rad);
            CGContextAddArcToPoint(self.0, r.x, y2, r.x, r.y, rad); CGContextAddArcToPoint(self.0, r.x, r.y, x2, r.y, rad);
            CGContextClosePath(self.0); CGContextFillPath(self.0);
        }
    }
    /// 테두리만 있는 둥근 네모
    pub fn edge(self, r: R, rad: f64, c: Rgb, a: f64, w: f64) {
        self.pen(c, a, w); let (x2, y2) = (r.x + r.w, r.y + r.h);
        unsafe {
            CGContextBeginPath(self.0); CGContextMoveToPoint(self.0, r.x + rad, r.y);
            CGContextAddArcToPoint(self.0, x2, r.y, x2, y2, rad); CGContextAddArcToPoint(self.0, x2, y2, r.x, y2, rad);
            CGContextAddArcToPoint(self.0, r.x, y2, r.x, r.y, rad); CGContextAddArcToPoint(self.0, r.x, r.y, x2, r.y, rad);
            CGContextClosePath(self.0); CGContextStrokePath(self.0);
        }
    }
    /// 현재 NSGraphicsContext 에 쓴다
    pub fn text(self, s: &str, x: f64, y: f64, f: Face, c: Rgb) { unsafe { NSString::from_str(s).drawAtPoint_withAttributes(NSPoint { x, y }, Some(&attr(f, c))) } }
    pub fn poly(self, p: &[P], c: Rgb) {
        unsafe {
            self.pen((1.0, 1.0, 1.0), 1.0, 2.0); CGContextAddLines(self.0, p.as_ptr(), p.len()); CGContextClosePath(self.0); CGContextStrokePath(self.0);
            self.ink(c, 1.0); CGContextAddLines(self.0, p.as_ptr(), p.len()); CGContextClosePath(self.0); CGContextFillPath(self.0);
        }
    }
}

type Attr = Retained<NSDictionary<NSString, AnyObject>>;
thread_local! {
    static ATTR: RefCell<HashMap<(Face, [u8; 3]), Attr>> = RefCell::default();
    static SIZE: RefCell<HashMap<(Face, String), (f64, f64)>> = RefCell::default();
}
fn attr(f: Face, c: Rgb) -> Attr {
    let k = [c.0, c.1, c.2].map(|v| (v * 255.0) as u8);
    ATTR.with_borrow_mut(|m| m.entry((f, k)).or_insert_with(|| unsafe {
        let (size, w) = f.font(); let weight: f64 = match w { 700 => 0.4, 600 => 0.3, 500 => 0.23, _ => 0.0 };
        let font: Retained<NSFont> = msg_send![objc2::class!(NSFont), systemFontOfSize: size, weight: weight];
        let col = NSColor::colorWithSRGBRed_green_blue_alpha(c.0, c.1, c.2, 1.0);
        let (font, col): (Retained<AnyObject>, Retained<AnyObject>) = (Retained::cast_unchecked(font), Retained::cast_unchecked(col));
        NSDictionary::from_retained_objects(&[NSFontAttributeName, NSForegroundColorAttributeName], &[font, col])
    }).clone())
}
pub fn text_size(s: &str, f: Face) -> (f64, f64) {
    SIZE.with_borrow_mut(|m| {
        if m.len() > 400 { m.clear() }
        *m.entry((f, s.to_string())).or_insert_with(|| { let z: NSSize = unsafe { NSString::from_str(s).sizeWithAttributes(Some(&attr(f, crate::geom::WHITE))) }; (z.width, z.height) })
    })
}

/// 화면공유 없이 그림을 확인할 때 쓰는 메모리 화폭. 픽셀은 BGRA 다.
pub struct Canvas { pub buf: Vec<u8>, pub w: usize, pub h: usize, ctx: objc2_core_foundation::CFRetained<CGContext> }
impl Canvas {
    pub fn new(w: usize, h: usize, k: usize) -> Self {
        let (w, h) = (w * k, h * k); let mut buf = vec![0u8; w * h * 4];
        let cs = CGColorSpace::new_device_rgb();
        // 8192 | 2 = BGRA, 알파 미리 곱함
        let ctx = unsafe { CGBitmapContextCreate(buf.as_mut_ptr().cast(), w, h, 8, w * 4, cs.as_deref(), 8192 | 2) }.unwrap();
        CGContext::translate_ctm(Some(&ctx), 0.0, h as f64); CGContext::scale_ctm(Some(&ctx), k as f64, -(k as f64));
        Canvas { buf, w, h, ctx }
    }
    pub fn draw(&mut self, s: &mut Board, w: f64, h: f64, t: f64) { self.paint(|c| s.draw(c, w, h, t)) }
    pub fn paint(&mut self, f: impl FnOnce(Ctx)) {
        NSGraphicsContext::setCurrentContext(Some(&NSGraphicsContext::graphicsContextWithCGContext_flipped(&self.ctx, true)));
        let c = Ctx(&*self.ctx as *const CGContext as *mut _); c.setup(); objc2::rc::autoreleasepool(|_| f(c));
    }
}
