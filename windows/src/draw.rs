//! Direct2D 로 메모리 비트맵에 그린다. 투명 창에 그대로 올릴 수 있는 형식(BGRA, 알파 미리 곱함)이다.
use super::wide;
use crate::{geom::{Face, P, R, Rgb}, board::Board};
use std::{cell::{Cell, RefCell}, collections::HashMap};
use windows::{Win32::Graphics::{Direct2D::{Common::*, *}, DirectWrite::*, Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, Gdi::*}, Win32::Foundation::RECT, core::{PCWSTR, w}};
use windows_numerics::{Matrix3x2, Vector2};

struct Fonts { f: IDWriteFactory, formats: HashMap<Face, IDWriteTextFormat>, sizes: HashMap<(Face, String), (f64, f64)> }
thread_local! {
    static D2D: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }.expect("Direct2D");
    static FONTS: RefCell<Fonts> = RefCell::new(Fonts { f: unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.expect("DirectWrite"), formats: HashMap::new(), sizes: HashMap::new() });
}
fn layout(s: &str, f: Face) -> Option<IDWriteTextLayout> {
    FONTS.with_borrow_mut(|t| unsafe {
        if !t.formats.contains_key(&f) {
            let (size, weight) = f.font();
            let x = t.f.CreateTextFormat(w!("Malgun Gothic"), None, DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size as f32, w!("ko-kr")).ok()?;
            let _ = x.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP); t.formats.insert(f, x);
        }
        let u = wide(s); t.f.CreateTextLayout(&u[..u.len() - 1], &t.formats[&f], 4000.0, 200.0).ok()
    })
}
pub fn text_size(s: &str, f: Face) -> (f64, f64) {
    let k = (f, s.to_string());
    if let Some(z) = FONTS.with_borrow(|t| t.sizes.get(&k).copied()) { return z }
    let mut m = DWRITE_TEXT_METRICS::default();
    if let Some(l) = layout(s, f) { let _ = unsafe { l.GetMetrics(&mut m) }; }
    let z = (m.widthIncludingTrailingWhitespace as f64, m.height as f64);
    FONTS.with_borrow_mut(|t| { if t.sizes.len() > 400 { t.sizes.clear() } t.sizes.insert(k, z); }); z
}

struct Inner { rt: ID2D1RenderTarget, fac: ID2D1Factory, brush: ID2D1SolidColorBrush, alpha: Cell<f64>, off: Cell<(f64, f64)>, zoom: Cell<f64>, k: f64 }
/// draw 가 도는 동안에만 유효하다
#[derive(Clone, Copy)] pub struct Ctx(*const Inner);
fn v(p: P) -> Vector2 { Vector2 { x: p.x as f32, y: p.y as f32 } }
fn rect(r: R) -> D2D_RECT_F { D2D_RECT_F { left: r.x as f32, top: r.y as f32, right: (r.x + r.w) as f32, bottom: (r.y + r.h) as f32 } }

impl Ctx {
    fn i(&self) -> &Inner { unsafe { &*self.0 } }
    fn place(self) { let (i, o) = (self.i(), self.i().off.get()); let k = (i.k * i.zoom.get()) as f32; unsafe { i.rt.SetTransform(&Matrix3x2 { m11: k, m12: 0.0, m21: 0.0, m22: k, m31: (o.0 * i.k) as f32, m32: (o.1 * i.k) as f32 }) } }
    fn paint(&self, c: Rgb, a: f64) -> &ID2D1SolidColorBrush { let i = self.i(); unsafe { i.brush.SetColor(&D2D1_COLOR_F { r: c.0 as f32, g: c.1 as f32, b: c.2 as f32, a: (a * i.alpha.get()) as f32 }) } &i.brush }
    pub fn setup(self) { self.place() }
    pub fn layer(self, a: f64, f: impl FnOnce()) { let i = self.i(); let old = (i.alpha.get(), i.off.get()); i.alpha.set(old.0 * a); f(); i.alpha.set(old.0); i.off.set(old.1); self.place() }
    pub fn shift(self, x: f64, y: f64) { let (o, z) = (self.i().off.get(), self.i().zoom.get()); self.i().off.set((o.0 + x * z, o.1 + y * z)); self.place() }
    /// r 안에만, k 배 크기로 그린다. 안에서는 r 의 왼쪽 위가 원점이다.
    pub fn within(self, r: R, k: f64, f: impl FnOnce()) {
        let i = self.i(); let old = (i.off.get(), i.zoom.get());
        self.place(); unsafe { i.rt.PushAxisAlignedClip(&rect(r), D2D1_ANTIALIAS_MODE_ALIASED) }
        i.off.set((old.0.0 + r.x * old.1, old.0.1 + r.y * old.1)); i.zoom.set(old.1 * k); self.place(); f();
        i.off.set(old.0); i.zoom.set(old.1); self.place(); unsafe { i.rt.PopAxisAlignedClip() }
    }
    fn path(&self, p: &[P], closed: bool) -> Option<ID2D1PathGeometry> {
        unsafe {
            let g = self.i().fac.CreatePathGeometry().ok()?; let s = g.Open().ok()?;
            s.BeginFigure(v(p[0]), if closed { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW });
            for q in &p[1..] { s.AddLine(v(*q)) }
            s.EndFigure(if closed { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN }); s.Close().ok()?; Some(g)
        }
    }
    fn style(&self, dash: &[f64], w: f64) -> Option<ID2D1StrokeStyle> {
        // Direct2D 는 점선 길이를 선 굵기의 배수로 받는다
        let d: Vec<f32> = dash.iter().map(|x| (x / w) as f32).collect();
        let p = D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, dashCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 10.0,
            dashStyle: if d.is_empty() { D2D1_DASH_STYLE_SOLID } else { D2D1_DASH_STYLE_CUSTOM }, dashOffset: 0.0 };
        unsafe { self.i().fac.CreateStrokeStyle(&p, if d.is_empty() { None } else { Some(&d) }).ok() }
    }
    /// 밝은 차트에서도 보이도록 어두운 테두리를 먼저 깐다
    pub fn line(self, p: &[P], c: Rgb, a: f64, w: f64, dash: &[f64]) {
        if p.len() < 2 { return }
        let Some(g) = self.path(p, false) else { return };
        for (c, a, ww) in [((0.0, 0.0, 0.0), 0.28 * a, w + 1.5), (c, a, w)] { let s = self.style(dash, ww); unsafe { self.i().rt.DrawGeometry(&g, self.paint(c, a), ww as f32, s.as_ref()) } }
    }
    fn oval(p: P, r: f64) -> D2D1_ELLIPSE { D2D1_ELLIPSE { point: v(p), radiusX: r as f32, radiusY: r as f32 } }
    pub fn ring(self, p: P, r: f64, c: Rgb, a: f64, w: f64) { unsafe { self.i().rt.DrawEllipse(&Self::oval(p, r), self.paint(c, a), w as f32, None) } }
    pub fn disc(self, p: P, r: f64, c: Rgb, a: f64) { unsafe { self.i().rt.FillEllipse(&Self::oval(p, r), self.paint(c, a)) } }
    pub fn pill(self, r: R, rad: f64, c: Rgb, a: f64) { unsafe { self.i().rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(r), radiusX: rad as f32, radiusY: rad as f32 }, self.paint(c, a)) } }
    /// 테두리만 있는 둥근 네모
    pub fn edge(self, r: R, rad: f64, c: Rgb, a: f64, w: f64) { unsafe { self.i().rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(r), radiusX: rad as f32, radiusY: rad as f32 }, self.paint(c, a), w as f32, None) } }
    pub fn poly(self, p: &[P], c: Rgb) {
        let Some(g) = self.path(p, true) else { return }; let s = self.style(&[], 1.0);
        unsafe { self.i().rt.DrawGeometry(&g, self.paint((1.0, 1.0, 1.0), 1.0), 2.0, s.as_ref()); self.i().rt.FillGeometry(&g, self.paint(c, 1.0), None) }
    }
    pub fn text(self, s: &str, x: f64, y: f64, f: Face, c: Rgb) {
        if let Some(l) = layout(s, f) { unsafe { self.i().rt.DrawTextLayout(v(P { x, y }), &l, self.paint(c, 1.0), D2D1_DRAW_TEXT_OPTIONS_NONE) } }
    }
}

/// 메모리 화폭. w, h 는 실제 픽셀이고 k 는 화면 배율이다.
pub struct Canvas { pub buf: &'static mut [u8], pub w: usize, pub h: usize, pub dc: HDC, bmp: HBITMAP, old: HGDIOBJ, k: f64, rt: Option<ID2D1DCRenderTarget> }
impl Canvas {
    pub fn new(w: usize, h: usize, k: usize) -> Self { Self::scaled(w * k, h * k, k as f64).expect("화폭") }
    pub fn scaled(w: usize, h: usize, k: f64) -> Option<Self> {
        unsafe {
            let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let dc = CreateCompatibleDC(None); let old = SelectObject(dc, bmp.into());
            Some(Canvas { buf: std::slice::from_raw_parts_mut(bits.cast(), w * h * 4), w, h, dc, bmp, old, k, rt: None })
        }
    }
    pub fn clear(&mut self) { self.buf.fill(0) }
    /// w, h 는 배율을 나눈 논리 크기
    pub fn draw(&mut self, s: &mut Board, w: f64, h: f64, t: f64) { self.paint(|c| s.draw(c, w, h, t)) }
    pub fn paint(&mut self, f: impl FnOnce(Ctx)) { if self.try_paint(f).is_err() { self.rt = None } }
    fn try_paint(&mut self, f: impl FnOnce(Ctx)) -> windows::core::Result<()> {
        unsafe {
            let fac = D2D.with(|f| f.clone());
            if self.rt.is_none() {
                self.rt = Some(fac.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, ..Default::default() })?);
            }
            let rt = self.rt.as_ref().unwrap();
            rt.BindDC(self.dc, &RECT { left: 0, top: 0, right: self.w as i32, bottom: self.h as i32 })?;
            rt.BeginDraw(); rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = rt.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            let i = Inner { rt: rt.clone().into(), fac, brush, alpha: Cell::new(1.0), off: Cell::new((0.0, 0.0)), zoom: Cell::new(1.0), k: self.k };
            let c = Ctx(&i); c.setup(); f(c);
            let r = rt.EndDraw(None, None); let _ = GdiFlush(); r
        }
    }
}
impl Drop for Canvas { fn drop(&mut self) { unsafe { self.rt = None; SelectObject(self.dc, self.old); let _ = DeleteObject(self.bmp.into()); let _ = DeleteDC(self.dc); } } }
#[allow(dead_code)] const _: Option<PCWSTR> = None;
