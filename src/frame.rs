//! 캡처한 화면 한 장. 화면 메모리를 복사하지 않고 들고 있다가 분석할 때만 PNG 로 바꾼다.
use crate::geom::R;
use std::sync::Arc;
#[cfg(target_os = "macos")]
use objc2_core_foundation::CFRetained;
#[cfg(target_os = "macos")]
use objc2_core_video::{CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress};

pub enum Pixels {
    #[cfg(target_os = "macos")]
    Screen(CFRetained<CVPixelBuffer>),
    Memory(Vec<u8>),
}
pub struct Frame { pub px: Pixels, pub w: usize, pub h: usize, pub id: u64 }
// 캡처가 끝난 버퍼는 읽기만 한다
unsafe impl Send for Frame {}
unsafe impl Sync for Frame {}

/// 화면을 작은 흑백 그림으로 줄인 요약. 차트 안쪽만 골라 비교할 수 있다.
#[derive(Clone)]
pub struct Digest { w: usize, h: usize, px: Arc<[u8]> }
const DIGEST_W: usize = 640;

impl Frame {
    fn bgra<T>(&self, f: impl FnOnce(&[u8], usize) -> T) -> T {
        match &self.px {
            Pixels::Memory(v) => f(v, self.w * 4),
            #[cfg(target_os = "macos")]
            Pixels::Screen(b) => unsafe {
                CVPixelBufferLockBaseAddress(b, CVPixelBufferLockFlags::ReadOnly);
                let stride = CVPixelBufferGetBytesPerRow(b);
                let r = f(std::slice::from_raw_parts(CVPixelBufferGetBaseAddress(b) as *const u8, stride * self.h), stride);
                CVPixelBufferUnlockBaseAddress(b, CVPixelBufferLockFlags::ReadOnly);
                r
            },
        }
    }

    pub fn png(&self) -> Vec<u8> {
        self.bgra(|d, stride| {
            let mut rgb = Vec::with_capacity(self.w * self.h * 3);
            for row in d.chunks(stride).take(self.h) { for p in row[..self.w * 4].chunks_exact(4) { rgb.extend_from_slice(&[p[2], p[1], p[0]]) } }
            let mut out = Vec::with_capacity(rgb.len() / 8);
            let mut e = png::Encoder::new(&mut out, self.w as u32, self.h as u32);
            e.set_color(png::ColorType::Rgb);
            e.set_compression(png::Compression::Fast);
            e.write_header().and_then(|mut w| w.write_image_data(&rgb)).expect("png");
            out
        })
    }

    /// 바탕이 밝은 화면인지. 드문드문 골라 본 점의 절반 넘게 밝으면 그렇다고 본다.
    pub fn light(&self) -> bool {
        self.bgra(|d, stride| { let (mut on, mut n) = (0, 0); for y in (0..self.h).step_by(17) { for x in (0..self.w).step_by(13) { let i = y * stride + x * 4; if i + 2 >= d.len() { continue } n += 1; if d[i] as u32 + d[i + 1] as u32 + d[i + 2] as u32 > 480 { on += 1 } } } on * 2 > n })
    }

    pub fn digest(&self) -> Digest {
        self.bgra(|d, stride| {
            let w = DIGEST_W.min(self.w); let h = (self.h * w / self.w).max(1);
            let mut sum = vec![(0u32, 0u32); w * h];
            let cols: Vec<(usize, usize)> = (0..self.w).step_by(2).map(|x| (x * 4, x * w / self.w)).collect();
            for y in 0..self.h {
                let (row, q) = (y * stride, &mut sum[(y * h / self.h) * w..][..w]);
                for &(x, c) in &cols { let i = row + x; q[c].0 += (d[i] as u32 * 29 + d[i + 1] as u32 * 150 + d[i + 2] as u32 * 77) >> 8; q[c].1 += 1 }
            }
            Digest { w, h, px: sum.into_iter().map(|(s, n)| (s / n.max(1)) as u8).collect() }
        })
    }

    pub fn load(path: &str) -> Frame {
        let mut r = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).expect("이미지를 열 수 없음")));
        r.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        let mut r = r.read_info().expect("png");
        let mut v = vec![0; r.output_buffer_size().expect("png")];
        let i = r.next_frame(&mut v).expect("png");
        v.truncate(i.buffer_size());
        for p in v.chunks_exact_mut(4) { p.swap(0, 2) }
        Frame { px: Pixels::Memory(v), w: i.width as usize, h: i.height as usize, id: 0 }
    }
    /// 일부만 잘라 새 화면으로 만든다
    pub fn crop(&self, x: usize, y: usize, w: usize, h: usize) -> Frame {
        let (x, y) = (x.min(self.w - 1), y.min(self.h - 1)); let (w, h) = (w.clamp(1, self.w - x), h.clamp(1, self.h - y));
        let mut v = Vec::with_capacity(w * h * 4);
        self.bgra(|d, stride| for yy in y..y + h { v.extend_from_slice(&d[yy * stride + x * 4..yy * stride + (x + w) * 4]) });
        Frame { px: Pixels::Memory(v), w, h, id: self.id }
    }
    pub fn raw(&self) -> &[u8] {
        match &self.px {
            #[cfg(target_os = "macos")]
            Pixels::Screen(_) => &[],
            Pixels::Memory(v) => v,
        }
    }

    /// BGRA 화면을 긴 변이 max 를 넘지 않게 줄여 담는다. 여러 점을 평균 내어 작은 글자가 뭉개지지 않게 한다.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn shrink(src: &[u8], stride: usize, w: usize, h: usize, max: usize, id: u64) -> Frame {
        let k = (max as f64 / w.max(h) as f64).min(1.0);
        let (nw, nh) = (((w as f64 * k).round() as usize).max(1), ((h as f64 * k).round() as usize).max(1));
        let mut out = vec![255u8; nw * nh * 4];
        if (nw, nh) == (w, h) {
            for (o, i) in out.chunks_exact_mut(w * 4).zip(src.chunks(stride)) { o.copy_from_slice(&i[..w * 4]); for p in o.chunks_exact_mut(4) { p[3] = 255 } }
        } else {
            let xs: Vec<(usize, usize)> = (0..nw).map(|x| (x * w / nw, ((x + 1) * w).div_ceil(nw).min(w))).collect();
            for (y, row) in out.chunks_exact_mut(nw * 4).enumerate() {
                let (y0, y1) = (y * h / nh, ((y + 1) * h).div_ceil(nh).min(h));
                for (o, &(x0, x1)) in row.chunks_exact_mut(4).zip(&xs) {
                    let mut s = [0u32; 3];
                    for yy in y0..y1 { for p in src[yy * stride + x0 * 4..yy * stride + x1 * 4].chunks_exact(4) { s[0] += p[0] as u32; s[1] += p[1] as u32; s[2] += p[2] as u32 } }
                    let n = ((y1 - y0) * (x1 - x0)) as u32; o[0] = (s[0] / n) as u8; o[1] = (s[1] / n) as u8; o[2] = (s[2] / n) as u8;
                }
            }
        }
        Frame { px: Pixels::Memory(out), w: nw, h: nh, id }
    }
}

/// r 안을 cols x rows 칸으로 나눠, 밝기가 by 보다 크게 달라진 칸의 비율. slide 면 b 가 왼쪽으로 그만큼 밀렸다고 보고 맞춰 비교한다.
fn differ(a: &Digest, b: &Digest, r: &R, cols: usize, rows: usize, by: u32, slide: usize) -> f64 {
    if (a.w, a.h) != (b.w, b.h) { return 1.0 }
    let (x0, y0) = ((r.x * a.w as f64) as usize, (r.y * a.h as f64) as usize);
    let (w, h) = (((r.w * a.w as f64) as usize).min(a.w - x0.min(a.w)), ((r.h * a.h as f64) as usize).min(a.h - y0.min(a.h)));
    let w = w.saturating_sub(slide); let (cols, rows) = (cols.min(w), rows.min(h)); if cols == 0 || rows == 0 { return 0.0 }
    let mut c = vec![(0u32, 0u32, 0u32); cols * rows];
    for y in 0..h { for x in 0..w { let (i, q) = ((y0 + y) * a.w + x0 + x, &mut c[y * rows / h * cols + x * cols / w]); q.0 += a.px[i + slide] as u32; q.1 += b.px[i] as u32; q.2 += 1 } }
    c.iter().filter(|q| q.0.abs_diff(q.1) > by * q.2).count() as f64 / c.len() as f64
}
impl Digest {
    /// 위아래로 늘이거나 옮긴 그림. 새 높이 = k * 옛 높이 + t (0..1)
    pub fn warp(&self, k: f64, t: f64) -> Digest {
        let mut px = Vec::with_capacity(self.px.len());
        for y in 0..self.h { let o = ((y as f64 + 0.5) / self.h as f64 - t) / k * self.h as f64; let o = (o.max(0.0) as usize).min(self.h - 1); px.extend_from_slice(&self.px[o * self.w..(o + 1) * self.w]) }
        Digest { w: self.w, h: self.h, px: px.into() }
    }
}
/// 종목이나 시간 단위를 바꾼 것처럼 통째로 달라진 정도 (0..1)
pub fn changed(a: &Digest, b: &Digest, r: &R) -> f64 { differ(a, b, r, 24, 14, 10, 0) }
/// old 를 왼쪽으로 조금 밀면 new 와 거의 같아지는지. 봉이 굵은 차트에서 새 봉이 생긴 것을 종목 전환과 가려낸다.
pub fn slid(new: &Digest, old: &Digest, r: &R) -> bool {
    let most = (r.w * old.w as f64 * 0.08) as usize; let now = changed(new, old, r);
    (1..=most).any(|s| differ(old, new, r, 24, 14, 10, s) < now * 0.35)
}
/// 새 봉이 쌓여 차트가 옆으로 밀린 정도 (0..1). 가격만 움직일 때는 거의 0 이다.
pub fn drifted(a: &Digest, b: &Digest, r: &R) -> f64 { differ(a, b, r, 96, 48, 20, 0) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn shrink_keeps_shape_and_color() {
        // 줄마다 여분 바이트가 붙은 화면
        let (w, h, stride) = (3000, 1500, 3000 * 4 + 64); let mut v = vec![9u8; stride * h];
        for y in 0..h { for x in 0..w { let i = y * stride + x * 4; v[i..i + 4].copy_from_slice(if x < w / 2 { &[10, 20, 30, 0] } else { &[200, 100, 50, 0] }) } }
        let f = Frame::shrink(&v, stride, w, h, 1920, 7); assert_eq!((f.w, f.h, f.id), (1920, 960, 7));
        assert_eq!(&f.raw()[..4], &[10, 20, 30, 255]); let e = f.raw().len(); assert_eq!(&f.raw()[e - 4..], &[200, 100, 50, 255]);
        let same = Frame::shrink(&v, stride, w, h, 4000, 0); assert_eq!((same.w, same.h, same.raw().len()), (w, h, w * h * 4));
    }
    #[test] fn png_round_trip() {
        let f = Frame::shrink(&[1, 2, 3, 0, 4, 5, 6, 0], 8, 2, 1, 10, 0); let p = std::env::temp_dir().join("chart-overlay-test.png");
        std::fs::write(&p, f.png()).unwrap(); assert_eq!(Frame::load(p.to_str().unwrap()).raw(), f.raw());
    }
    const ALL: R = R { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
    #[test] fn drift_sees_new_candles_but_not_price_ticks() {
        let (w, h) = (1400, 840);
        // 5픽셀 간격의 얇은 봉이 물결 모양으로 늘어선 차트
        let chart = |shift: usize, tick: usize| {
            let mut v = vec![20u8; w * h * 4];
            let mut bar = |x: usize, y: usize, t: usize| for yy in y..y + t { for xx in x..x + 4 { let i = (yy * w + xx) * 4; v[i..i + 3].fill(220) } };
            for n in 0..240 { let k = (n + shift) as f64; bar(20 + n * 5, (300.0 + 160.0 * (k * 0.06).sin() + 30.0 * (k * 0.31).sin()) as usize, 18) }
            bar(1220, 300, 18 + tick); Frame::shrink(&v, w * 4, w, h, 1920, 0).digest()
        };
        let a = chart(0, 0);
        assert!(drifted(&a, &chart(0, 60), &ALL) < 0.01); assert!(drifted(&a, &chart(6, 0), &ALL) > 0.03, "{}", drifted(&a, &chart(6, 0), &ALL));
    }
}
