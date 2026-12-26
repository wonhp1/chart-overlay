//! 고른 창 하나를 Windows.Graphics.Capture 로 실시간으로 받는다.
use super::{on_main, ui};
use crate::{allow::Need, core, frame::Frame};
use std::{sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}}, thread, time::{Duration, Instant}};
use windows::{Graphics::{Capture::*, DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat}, SizeInt32}, Win32::{Foundation::{E_ACCESSDENIED, HMODULE, HWND}, Graphics::{Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP}, Direct3D11::*, Dxgi::IDXGIDevice},
    System::WinRT::{Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess}, Graphics::Capture::IGraphicsCaptureItemInterop, RO_INIT_MULTITHREADED, RoInitialize}, UI::WindowsAndMessaging::{IsIconic, IsWindow}}, core::{Interface, Result, factory}};

/// 분석에 보내는 이미지의 긴 변. 더 크게 보내도 정확도는 거의 같고 느려진다.
const MAX_EDGE: usize = 1920;
/// 최소화했다가 되돌리면 이만큼 기다린다. 그동안의 화면은 움직이는 중이라 화면이 바뀐 것으로 잘못 보인다.
const CALM: Duration = Duration::from_millis(500);
/// 크기가 바뀐 뒤 이만큼 새 화면이 없으면 캡처를 다시 연다. 멈춰 있는 창은 다음 화면을 보내지 않을 때가 있다.
const STUCK: Duration = Duration::from_millis(400);
static LATEST: Mutex<Option<Arc<Frame>>> = Mutex::new(None);
static SEQ: AtomicU64 = AtomicU64::new(1);
/// 공유할 때마다 하나씩 늘어난다. 옛 캡처 스레드는 번호가 달라지면 스스로 끝난다.
static RUN: AtomicU64 = AtomicU64::new(0);

pub fn latest() -> Option<Arc<Frame>> { LATEST.lock().unwrap().clone() }
pub fn pick() { ui::pick_window() }
pub fn stop() { RUN.fetch_add(1, Ordering::SeqCst); *LATEST.lock().unwrap() = None }
/// 창 크기는 캡처 스레드가 스스로 따라간다. 옛 비율의 화면만 버린다.
/// 새 크기의 화면이 이미 와 있으면 남겨 둔다. 멈춰 있는 차트는 다음 화면을 보내지 않기 때문이다.
pub fn resize((w, h): (f64, f64)) {
    let mut l = LATEST.lock().unwrap();
    if l.as_ref().is_some_and(|f| (f.w as f64 / f.h as f64 - w / h).abs() > 0.004) { *l = None }
}

pub fn start(hwnd: isize) {
    stop(); let run = RUN.load(Ordering::SeqCst);
    let live = move || RUN.load(Ordering::SeqCst) == run;
    thread::spawn(move || {
        let r = capture(hwnd, &live, || on_main(move || if live() { core::started(hwnd as i64) }), |f| {
            let d = f.digest();
            { let mut l = LATEST.lock().unwrap(); if !live() { return } *l = Some(Arc::new(f)); }
            on_main(move || if live() { core::frame(d) });
        });
        let no = r.as_ref().is_err_and(|e| e.code() == E_ACCESSDENIED); let m = r.err().map(|e| format!("화면을 받을 수 없습니다: {}", e.message()));
        on_main(move || if live() { stop(); if no { core::denied(Need::Screen) } else { core::stopped(m) } });
    });
}

fn device(kind: D3D_DRIVER_TYPE) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut d = None; let mut c = None;
    unsafe { D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut d), None, Some(&mut c))? };
    Ok((d.unwrap(), c.unwrap()))
}

/// 창이 닫히면 Ok, 캡처가 안 되면 Err. ready 는 첫 준비가 끝났을 때 한 번 부른다.
pub fn capture(hwnd: isize, live: &dyn Fn() -> bool, ready: impl FnOnce(), mut on: impl FnMut(Frame)) -> Result<()> {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
        let h = HWND(hwnd as *mut _);
        let item: GraphicsCaptureItem = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForWindow(h)?;
        let (dev, ctx) = device(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| device(D3D_DRIVER_TYPE_WARP))?;
        let rt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dev.cast::<IDXGIDevice>()?)?.cast()?;
        let mut size = item.Size()?; let fmt = DirectXPixelFormat::B8G8R8A8UIntNormalized;
        let open = |size| -> Result<_> {
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&rt, fmt, 2, size)?;
            let ses = pool.CreateCaptureSession(&item)?;
            let _ = ses.SetIsCursorCaptureEnabled(false);
            ses.StartCapture()?; Ok((pool, ses))
        };
        let (mut pool, mut ses) = open(size)?; ready();
        let mut calm = Instant::now(); let mut held: Option<Frame> = None; let mut resized: Option<Instant> = None;
        let mut copy: Option<(ID3D11Texture2D, u32, u32)> = None;
        while live() && IsWindow(Some(h)).as_bool() {
            thread::sleep(Duration::from_millis(66));
            let mut last = None; while let Ok(f) = pool.TryGetNextFrame() { last = Some(f) }     // 밀린 화면은 버리고 가장 최근 것만
            if IsIconic(h).as_bool() { calm = Instant::now() + CALM; held = None; continue }
            if Instant::now() >= calm && last.is_none() && let Some(f) = held.take() { on(f) }
            if last.is_none() && resized.is_some_and(|t| t.elapsed() > STUCK) { let _ = ses.Close(); let _ = pool.Close(); (pool, ses) = open(size)?; resized = Some(Instant::now()) }
            let Some(f) = last else { continue };
            let z = f.ContentSize()?;
            if (z.Width, z.Height) != (size.Width, size.Height) {
                // 크기가 바뀐 화면은 잘렸을 수 있으니 버리고 새 크기로 다시 받는다
                if z.Width > 0 && z.Height > 0 { size = SizeInt32 { ..z }; drop(f); held = None; pool.Recreate(&rt, fmt, 2, size)?; resized = Some(Instant::now()) }
                continue;
            }
            let tex: ID3D11Texture2D = f.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
            let mut d = D3D11_TEXTURE2D_DESC::default(); tex.GetDesc(&mut d);
            if copy.as_ref().is_none_or(|c| (c.1, c.2) != (d.Width, d.Height)) {
                let n = D3D11_TEXTURE2D_DESC { MipLevels: 1, ArraySize: 1, Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0, ..d };
                let mut t = None; dev.CreateTexture2D(&n, None, Some(&mut t))?; copy = Some((t.unwrap(), d.Width, d.Height));
            }
            let c = &copy.as_ref().unwrap().0;
            ctx.CopyResource(c, &tex); drop(f);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default(); ctx.Map(c, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let (w, h) = ((size.Width as u32).min(d.Width) as usize, (size.Height as u32).min(d.Height) as usize);
            let px = std::slice::from_raw_parts(m.pData as *const u8, m.RowPitch as usize * h);
            let fr = Frame::shrink(px, m.RowPitch as usize, w, h, MAX_EDGE, SEQ.fetch_add(1, Ordering::Relaxed));
            ctx.Unmap(c, 0); resized = None;
            if Instant::now() < calm { held = Some(fr) } else { held = None; on(fr) }
        }
        let _ = ses.Close(); let _ = pool.Close(); Ok(())
    }
}
