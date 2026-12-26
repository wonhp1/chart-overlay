//! 그리기에 쓰는 좌표와 색. 두 운영체제가 같이 쓴다.
pub type Rgb = (f64, f64, f64);
#[repr(C)] #[derive(Clone, Copy)] pub struct P { pub x: f64, pub y: f64 }
#[repr(C)] #[derive(Clone, Copy, Debug, PartialEq)] pub struct R { pub x: f64, pub y: f64, pub w: f64, pub h: f64 }
impl R {
    pub fn hits(&self, o: &R, gap: f64) -> bool { self.x - gap < o.x + o.w && o.x < self.x + self.w + gap && self.y - gap < o.y + o.h && o.y < self.y + self.h + gap }
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)] pub enum Face { Label, Name, Price, Note, Entry, Title, Body, Big }
impl Face {
    /// 글자 크기와 굵기(400 보통, 700 굵게)
    pub fn font(self) -> (f64, i32) { match self { Face::Label => (11.0, 500), Face::Name => (10.0, 600), Face::Price => (13.0, 600), Face::Note => (11.0, 500), Face::Entry => (17.0, 700), Face::Title => (13.0, 600), Face::Body => (12.0, 500), Face::Big => (22.0, 700) } }
}
pub const WHITE: Rgb = (1.0, 1.0, 1.0);
/// 표와 창의 어두운 바탕
pub const INK: Rgb = (0.075, 0.082, 0.102);
