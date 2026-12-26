//! 맥에서 화면에 손대는 부분.
pub mod capture; pub mod draw; pub mod overlay; pub mod ui;

pub fn on_main(f: impl FnOnce() + Send + 'static) { dispatch2::DispatchQueue::main().exec_async(f) }

/// 켜진 뒤에 앱 파일이 바뀌었거나 옮겨졌는지. 처음 부를 때의 파일을 기억해 둔다.
pub fn moved() -> bool {
    use std::os::unix::fs::MetadataExt;
    static FIRST: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    let id = || std::env::current_exe().and_then(std::fs::metadata).ok().map(|m| m.ino());
    *FIRST.get_or_init(id) != id()
}

/// 이곳 시각 "2026-12-25 19:41:05"
pub fn clock() -> String {
    #[repr(C)] struct Tm { sec: i32, min: i32, hour: i32, day: i32, mon: i32, year: i32, rest: [i32; 3], gmt: i64, zone: *const u8 }
    unsafe extern "C" { fn time(t: *mut i64) -> i64; fn localtime_r(t: *const i64, o: *mut Tm) -> *mut Tm; }
    unsafe { let t = time(std::ptr::null_mut()); let mut o: Tm = std::mem::zeroed(); localtime_r(&t, &mut o); format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", o.year + 1900, o.mon + 1, o.day, o.hour, o.min, o.sec) }
}

pub mod settings {
    /// 채점 기록을 두는 폴더
    pub fn dir() -> std::path::PathBuf { std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support/ChartOverlay") }
    use objc2_foundation::{NSString, NSUserDefaults};
    use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};
    pub fn get(k: &str) -> Option<String> { NSUserDefaults::standardUserDefaults().stringForKey(&NSString::from_str(k)).map(|s| s.to_string()) }
    pub fn set(k: &str, v: &str) { unsafe { NSUserDefaults::standardUserDefaults().setObject_forKey(Some(&NSString::from_str(v)), &NSString::from_str(k)) } }
    // API 키는 키체인에만 둔다
    const KEY: (&str, &str) = ("local.chart-overlay-rs", "anthropic-api-key");
    pub fn key() -> Option<String> {
        std::env::var("ANTHROPIC_API_KEY").ok().or_else(|| get_generic_password(KEY.0, KEY.1).ok().and_then(|b| String::from_utf8(b).ok())).filter(|k| !k.is_empty())
    }
    pub fn save_key(k: &str) -> bool { if k.is_empty() { let _ = delete_generic_password(KEY.0, KEY.1); true } else { set_generic_password(KEY.0, KEY.1, k.as_bytes()).is_ok() } }
}

pub mod process {
    use crate::ai::Ai; use std::process::Command;
    pub const KEEP_ENV: &[&str] = &[];
    fn home() -> String { std::env::var("HOME").unwrap_or_default() }
    pub fn find_cli(ai: Ai) -> Option<String> {
        let (h, n) = (home(), ai.program());
        // 개발용 빌드에서만: 빈 홈 폴더로 처음 켠 컴퓨터를 흉내 낸다
        if cfg!(debug_assertions) && std::env::var_os("CHART_FRESH").is_some() { return Some(format!("{h}/.local/bin/{n}")).filter(|p| std::path::Path::new(p).exists()) }
        let mut v = vec![format!("{h}/.local/bin/{n}"), format!("/opt/homebrew/bin/{n}"), format!("/usr/local/bin/{n}")]; if ai == Ai::Claude { v.push(format!("{h}/.claude/local/claude")) }
        v.into_iter().find(|p| std::path::Path::new(p).exists())
    }
    pub fn prepare(c: &mut Command, prompt: &str) -> Result<(), String> {
        c.args(["--system-prompt", prompt]).env("PATH", path()); Ok(())
    }
    fn path() -> String { format!("{}/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:{}/.local/bin", if cfg!(debug_assertions) { format!("{}/bin:", home()) } else { String::new() }, home()) }
    pub fn quiet(c: &mut Command) { c.env("PATH", path()); }
    /// 각 회사의 공식 설치 프로그램
    pub fn installer(ai: Ai) -> Command {
        let url = match ai { Ai::Claude => "https://claude.ai/install.sh", Ai::Gpt => "https://chatgpt.com/codex/install.sh", Ai::Gemini => "https://antigravity.google/cli/install.sh" };
        let mut c = Command::new("/bin/bash"); c.args(["-c", &format!("set -o pipefail; /usr/bin/curl -fsSL {url} | {}", if ai == Ai::Gpt { "/bin/sh" } else { "/bin/bash" })]).env("CODEX_NON_INTERACTIVE", "1"); c
    }
    /// 딸린 프로그램까지 한꺼번에 멈출 수 있게 묶는다
    pub fn group(c: &mut Command) { use std::os::unix::process::CommandExt; c.process_group(0); }
    pub fn kill_tree(pid: u32) { unsafe extern "C" { fn kill(p: i32, s: i32) -> i32; } unsafe { kill(-(pid as i32), 15); } }
    pub fn kill(pid: u32) { unsafe extern "C" { fn kill(p: i32, s: i32) -> i32; } unsafe { kill(pid as i32, 15); } }
    pub fn tls() -> ureq::tls::TlsConfig { ureq::tls::TlsConfig::default() }
}

/// 개발용: 준비한 화면들을 0.2초마다 바꿔 넣으며 앱의 판단을 그대로 돌려 본다. 중간에 둘째 묶음으로 바꾼다.
pub fn simulate(a: Vec<crate::frame::Frame>, b: Vec<crate::frame::Frame>, half: f64) {
    use crate::core; use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    let app = NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap()); app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    core::start(); core::started(0); let t0 = core::now(); let (n, swapped) = (std::cell::Cell::new(0usize), std::cell::Cell::new(false));
    ui::timer(0.2, move || {
        let t = core::now() - t0; n.set(n.get() + 1);
        if t > half * 2.0 { println!("{t:6.1}초  끝"); core::quit(); std::process::exit(0) }
        if t > half && !swapped.replace(t > half) { println!("{:6.1}초  --- 차트 하나의 종목을 바꿈 ---", core::now()) }
        let v = if t > half { &b } else { &a }; let f = &v[n.get() % v.len()]; capture::inject(f.crop(0, 0, f.w, f.h));
    });
    ui::timer(1.0 / 60.0, core::step); app.run();
}

/// 개발용: 이미 떠 있는 창 위에 그림만 붙여 본다
pub fn test_app(f: impl FnOnce()) {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    let a = NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap());
    a.setActivationPolicy(NSApplicationActivationPolicy::Accessory); f(); ui::timer(1.0 / 60.0, || { overlay::step(); }); a.run();
}
