//! 고른 AI 의 공식 CLI 를 공식 설치 프로그램으로 설치하고 공식 로그인 창을 연다.
//! 로그인은 그 CLI 와 브라우저가 처리한다. 이 앱은 비밀번호나 토큰을 받지도 읽지도 않는다.
use crate::{ai::{Ai, clean}, platform::{on_main, process}};
use std::{io::Read, process::{Command, Stdio}, sync::{Arc, Mutex, MutexGuard}, thread, time::{Duration, Instant}};

#[derive(Clone, Copy, PartialEq, Debug)] pub enum Work { Install, Login }
#[derive(Clone, PartialEq, Debug)] pub enum End { Done, Stopped, Late, Failed(String) }

/// 지금 하는 일. pid 는 살아 있는 동안에만 들어 있어 엉뚱한 프로그램을 끄지 않는다.
struct Now { work: Work, since: Instant, pid: Option<u32>, end: Option<End> }
static NOW: Mutex<Option<Now>> = Mutex::new(None);
fn now() -> MutexGuard<'static, Option<Now>> { NOW.lock().unwrap_or_else(|e| e.into_inner()) }

/// 하고 있는 일과 지난 시간(초)
pub fn doing() -> Option<(Work, u64)> { now().as_ref().map(|n| (n.work, n.since.elapsed().as_secs())) }
/// 하던 일을 멈춘다. 끝났다는 알림은 시작할 때 준 함수로 간다.
pub fn stop() { halt(End::Stopped) }
fn halt(why: End) { if let Some(n) = &mut *now() && let Some(p) = n.pid { n.end = Some(why); process::kill_tree(p) } }

/// 시작했으면 true. 끝나면 done 을 메인 스레드에서 부른다.
pub fn start(ai: Ai, work: Work, done: impl FnOnce(End) + Send + 'static) -> bool {
    let (mut c, limit) = match work {
        Work::Install => (process::installer(ai), 1800),
        Work::Login => { let Some(cli) = process::find_cli(ai) else { return false }; let mut c = Command::new(cli); c.args(ai.login()); (c, 600) }
    };
    clean(&mut c); process::quiet(&mut c); run(work, c, Duration::from_secs(limit), move |e| on_main(move || done(e)))
}

fn run(work: Work, mut c: Command, limit: Duration, done: impl FnOnce(End) + Send + 'static) -> bool {
    let mut n = now(); if n.is_some() { return false }
    process::group(&mut c);
    let mut child = match c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn() { Ok(c) => c, Err(e) => { drop(n); done(End::Failed(e.to_string())); return true } };
    *n = Some(Now { work, since: Instant::now(), pid: Some(child.id()), end: None }); drop(n);
    // 오류 글의 끝부분만 남긴다. 표준 출력에는 로그인 주소가 나와 받지 않는다.
    let tail = Arc::new(Mutex::new(Vec::new()));
    if let Some(mut e) = child.stderr.take() { let t = tail.clone(); thread::spawn(move || { let mut b = [0; 1024]; while let Ok(k) = e.read(&mut b) && k > 0 { let mut t = t.lock().unwrap(); t.extend_from_slice(&b[..k]); let cut = t.len().saturating_sub(2000); t.drain(..cut); } }); }
    thread::spawn(move || {
        let t = Instant::now();
        let ok = loop {
            { let mut n = now(); match child.try_wait() { Ok(None) => {} r => { if let Some(n) = &mut *n { n.pid = None } break r.ok().flatten().is_some_and(|s| s.success()) } } }
            if t.elapsed() > limit { halt(End::Late) } thread::sleep(Duration::from_millis(150));
        };
        thread::sleep(Duration::from_millis(100));      // 남은 오류 글이 마저 들어올 틈
        let why = now().take().and_then(|n| n.end);
        done(if ok { End::Done } else { why.unwrap_or_else(|| End::Failed(String::from_utf8_lossy(&tail.lock().unwrap()).trim().to_string())) })
    });
    true
}

/// 설치가 안 된 까닭과 할 일
pub fn explain(raw: &str) -> &'static str {
    let l = raw.to_lowercase(); let has = |k: &[&str]| k.iter().any(|k| l.contains(k));
    if has(&["enospc", "no space", "not enough space", "disk full"]) { "저장 공간이 모자랍니다. 1GB쯤 비워 주세요." }
    else if has(&["checksum"]) { "받은 파일이 온전하지 않습니다. 다시 설치해 주세요." }
    else if has(&["could not resolve", "connect", "network", "timed out", "resolved", "failed to download", "failed to get", "curl:"]) { "인터넷 연결을 확인하고 다시 눌러 주세요." }
    else { "다시 안 되면 설치 방법을 눌러 주세요." }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*; use std::sync::mpsc::channel;
    fn sh(s: &str, ms: u64, after: impl FnOnce()) -> End {
        let (tx, rx) = channel(); let mut c = Command::new("/bin/sh"); c.args(["-c", s]);
        assert!(run(Work::Login, c, Duration::from_millis(ms), move |e| tx.send(e).unwrap())); after(); rx.recv_timeout(Duration::from_secs(5)).unwrap()
    }
    // 한 번에 하나만 돌 수 있어 한 시험 안에서 차례로 본다
    #[test] fn work_ends_once_and_leaves_nothing_running() {
        assert_eq!(sh("exit 0", 3000, || ()), End::Done); assert!(doing().is_none());
        assert_eq!(sh("echo bad >&2; exit 3", 3000, || ()), End::Failed("bad".into()));
        let f = std::env::temp_dir().join(format!("chart-setup-{}", std::process::id())); let s = format!("(sleep 2; touch {}) & sleep 20", f.display());
        assert_eq!(sh(&s, 9000, || { assert_eq!(doing().unwrap().0, Work::Login); assert!(!run(Work::Install, Command::new("true"), Duration::from_secs(1), |_| ())); thread::sleep(Duration::from_millis(300)); stop() }), End::Stopped);
        assert_eq!(sh("sleep 20", 300, || ()), End::Late); assert!(doing().is_none()); stop();
        // 멈추면 그 안에서 켠 것까지 꺼진다
        thread::sleep(Duration::from_millis(2300)); assert!(!f.exists());
        let (tx, rx) = channel(); assert!(run(Work::Install, Command::new("/no/such/thing"), Duration::from_secs(1), move |e| tx.send(e).unwrap())); assert!(matches!(rx.recv().unwrap(), End::Failed(_))); assert!(doing().is_none());
    }
    #[test] fn reasons_are_plain() { assert!(explain("curl: (6) Could not resolve host: claude.ai").contains("인터넷")); assert!(explain("ENOSPC: no space left").contains("공간")); assert!(explain("Checksum verification failed").contains("온전")); assert!(explain("").contains("설치 방법")) }
}
