//! macOS 화면공유 선택창으로 고른 창 하나를 실시간으로 받는다.
use super::on_main;
use crate::{allow::Need, core, frame::{Digest, Frame, Pixels}};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::{AnyThread, define_class, msg_send, rc::Retained, runtime::ProtocolObject};
use objc2_core_foundation::CGSize;
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSError, NSNumber, NSObject, NSObjectProtocol, NSString};
use objc2_screen_capture_kit::*;
use std::{cell::RefCell, sync::{Arc, Mutex, atomic::{AtomicU64, AtomicUsize, Ordering}}};

/// 분석에 보내는 이미지의 긴 변. 더 크게 보내도 정확도는 거의 같고 느려진다.
const MAX_EDGE: f64 = 1920.0;

// 캡처 스레드가 쓰고 메인 스레드가 읽는다
static LATEST: Mutex<Option<Arc<Frame>>> = Mutex::new(None);
static WANT: (AtomicUsize, AtomicUsize) = (AtomicUsize::new(0), AtomicUsize::new(0));
static SEQ: AtomicU64 = AtomicU64::new(1);

pub fn latest() -> Option<Arc<Frame>> { LATEST.lock().unwrap().clone() }

/// 다른 스레드에서 받은 객체를 메인 스레드로 넘길 때만 쓴다
struct Carry<T>(T);
unsafe impl<T> Send for Carry<T> {}
impl<T> Carry<T> { fn take(self) -> T { self.0 } }

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "COCaptureDelegate"]
    struct Delegate;
    unsafe impl NSObjectProtocol for Delegate {}
    unsafe impl SCContentSharingPickerObserver for Delegate {
        #[unsafe(method(contentSharingPicker:didCancelForStream:))]
        fn cancelled(&self, _p: &SCContentSharingPicker, _s: Option<&SCStream>) {}
        #[unsafe(method(contentSharingPicker:didUpdateWithFilter:forStream:))]
        fn picked(&self, _p: &SCContentSharingPicker, f: &SCContentFilter, _s: Option<&SCStream>) {
            let f = Carry(unsafe { Retained::retain(f as *const _ as *mut SCContentFilter) }.unwrap());
            on_main(move || start(&f.take()));
        }
        #[unsafe(method(contentSharingPickerStartDidFailWithError:))]
        fn failed(&self, e: &NSError) { let m = why(e); on_main(move || end(m)) }
    }
    unsafe impl SCStreamOutput for Delegate {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn output(&self, _s: &SCStream, b: &CMSampleBuffer, _t: SCStreamOutputType) { receive(b) }
    }
    unsafe impl SCStreamDelegate for Delegate {
        #[unsafe(method(stream:didStopWithError:))]
        fn ended(&self, s: &SCStream, _e: &NSError) {
            let id = s as *const _ as usize;
            on_main(move || if ST.with_borrow(|t| t.stream.as_ref().is_some_and(|x| Retained::as_ptr(x) as usize == id)) { stop(); core::stopped(None) });
        }
    }
);

/// 오류 글. 화면을 볼 권한이 없는 것이면 없다.
fn why(e: &NSError) -> Option<String> { if e.code() == SCStreamErrorCode::UserDeclined.0 { None } else { Some(e.localizedDescription().to_string()) } }
fn end(m: Option<String>) { match m { Some(m) => core::stopped(Some(m)), None => core::denied(Need::Screen) } }

struct State { delegate: Retained<Delegate>, queue: DispatchRetained<DispatchQueue>, stream: Option<Retained<SCStream>>, scale: f64, size: CGSize }
thread_local! {
    static ST: RefCell<State> = RefCell::new(State { delegate: unsafe { msg_send![Delegate::alloc(), init] }, queue: DispatchQueue::new("capture", None), stream: None, scale: 2.0, size: CGSize { width: 0.0, height: 0.0 } });
}

fn receive(b: &CMSampleBuffer) {
    unsafe {
        let Some(info) = b.sample_attachments_array(false) else { return };
        let info: &NSArray<NSDictionary<NSString, NSNumber>> = &*(&*info as *const _ as *const _);
        let status = info.firstObject().and_then(|d| d.objectForKey(SCStreamFrameInfoStatus)).map(|n| n.integerValue());
        if status != Some(SCFrameStatus::Complete.0) { return }
        let Some(px) = b.image_buffer() else { return };
        let (w, h) = (objc2_core_video::CVPixelBufferGetWidth(&px), objc2_core_video::CVPixelBufferGetHeight(&px));
        // 크기를 바꾼 직후에는 옛 비율의 화면이 한두 장 더 온다
        if (w, h) != (WANT.0.load(Ordering::Relaxed), WANT.1.load(Ordering::Relaxed)) { return }
        let f = Arc::new(Frame { px: Pixels::Screen(px), w, h, id: SEQ.fetch_add(1, Ordering::Relaxed) });
        let d: Digest = f.digest();
        *LATEST.lock().unwrap() = Some(f);
        on_main(move || core::frame(d));
    }
}

/// 개발용: 캡처 대신 준비한 화면을 넣는다
pub fn inject(mut f: Frame) { f.id = SEQ.fetch_add(1, Ordering::Relaxed); let d = f.digest(); *LATEST.lock().unwrap() = Some(Arc::new(f)); core::frame(d) }

pub fn pick() {
    // 켜져 있는 동안 앱 파일이 바뀌거나 옮겨지면 macOS 가 앱을 알아보지 못해 창 선택이 조용히 실패한다
    if super::moved() { core::stopped(Some("앱이 바뀌었습니다. 종료하고 다시 열어 주세요".into())); return }
    super::ui::activate();
    let d = ST.with_borrow(|s| s.delegate.clone());
    unsafe {
        let c = SCContentSharingPickerConfiguration::new();
        c.setAllowedPickerModes(SCContentSharingPickerMode::SingleWindow);
        if let Some(id) = NSBundle::mainBundle().bundleIdentifier() { c.setExcludedBundleIDs(&NSArray::from_retained_slice(&[id])) }
        let p = SCContentSharingPicker::sharedPicker();
        p.setDefaultConfiguration(&c);
        let o = ProtocolObject::from_ref(&*d);
        p.removeObserver(o); p.addObserver(o); p.setActive(true);
        p.presentPickerUsingContentStyle(SCShareableContentStyle::Window);
    }
}

fn config(scale: f64, z: CGSize) -> Retained<SCStreamConfiguration> {
    let k = scale.min(MAX_EDGE / z.width.max(z.height));
    let (w, h) = ((z.width * k).round() as usize, (z.height * k).round() as usize);
    WANT.0.store(w, Ordering::Relaxed); WANT.1.store(h, Ordering::Relaxed);
    unsafe {
        let c = SCStreamConfiguration::new();
        c.setWidth(w); c.setHeight(h);
        c.setMinimumFrameInterval(CMTime::new(1, 15));
        c.setQueueDepth(5); c.setShowsCursor(false); c.setIgnoreShadowsSingleWindow(true); c.setPixelFormat(u32::from_be_bytes(*b"BGRA"));
        c
    }
}

fn start(f: &SCContentFilter) {
    stop();
    let Some(w) = (unsafe { f.includedWindows().firstObject() }) else { core::stopped(Some("창 하나를 골라 주세요".into())); return };
    let id = unsafe { w.windowID() };
    let r = ST.with_borrow_mut(|s| unsafe {
        s.scale = f.pointPixelScale() as f64; s.size = f.contentRect().size;
        let st = SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), f, &config(s.scale, s.size), Some(ProtocolObject::from_ref(&*s.delegate)));
        st.addStreamOutput_type_sampleHandlerQueue_error(ProtocolObject::from_ref(&*s.delegate), SCStreamOutputType::Screen, Some(&s.queue))?;
        s.stream = Some(st.clone());
        Ok::<_, Retained<NSError>>(st)
    });
    match r {
        Err(e) => end(why(&e)),
        Ok(st) => {
            let done = RcBlock::new(move |e: *mut NSError| {
                let m = unsafe { e.as_ref() }.map(why);
                on_main(move || match m { Some(m) => { stop(); end(m) } None => core::started(id as i64) });
            });
            unsafe { st.startCaptureWithCompletionHandler(Some(&done)) }
        }
    }
}

pub fn stop() {
    if let Some(s) = ST.with_borrow_mut(|s| s.stream.take()) { unsafe { s.stopCaptureWithCompletionHandler(None) } }
    *LATEST.lock().unwrap() = None;
}

/// 창 크기가 바뀌면 캡처 비율도 맞춘다. 안 맞추면 여백이 생겨 좌표가 어긋난다.
pub fn resize((width, height): (f64, f64)) {
    let z = CGSize { width, height };
    ST.with_borrow_mut(|s| {
        let Some(st) = &s.stream else { return };
        if (z.width - s.size.width).abs() <= 1.0 && (z.height - s.size.height).abs() <= 1.0 { return }
        s.size = z; let c = config(s.scale, z); *LATEST.lock().unwrap() = None;
        unsafe { st.updateConfiguration_completionHandler(&c, None) }
    })
}
