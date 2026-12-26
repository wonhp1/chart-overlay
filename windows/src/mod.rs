//! 윈도우에서 화면에 손대는 부분.
pub mod capture; pub mod check; pub mod draw; pub mod overlay; pub mod ui;
pub use ui::on_main;

pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

/// 이곳 시각 "2026-12-25 19:41:05"
pub fn clock() -> String { let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }; format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond) }

pub mod settings {
    use super::wide;
    use std::{fs, path::PathBuf};
    use windows::{Win32::Security::Credentials::*, core::{PCWSTR, PWSTR}};
    pub fn dir() -> PathBuf { let d = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("ChartOverlay"); let _ = fs::create_dir_all(&d); d }
    fn all() -> Vec<(String, String)> { fs::read_to_string(dir().join("settings.txt")).unwrap_or_default().lines().filter_map(|l| l.split_once('=')).map(|(a, b)| (a.into(), b.into())).collect() }
    pub fn get(k: &str) -> Option<String> { all().into_iter().find(|x| x.0 == k).map(|x| x.1) }
    pub fn set(k: &str, v: &str) {
        let mut a = all(); a.retain(|x| x.0 != k); a.push((k.into(), v.into()));
        let _ = fs::write(dir().join("settings.txt"), a.iter().map(|(k, v)| format!("{k}={v}\n")).collect::<String>());
    }
    // API 키는 윈도우 자격 증명 관리자에만 둔다
    const KEY: &str = "ChartOverlay/anthropic-api-key";
    pub fn key() -> Option<String> {
        if let Ok(k) = std::env::var("ANTHROPIC_API_KEY") && !k.is_empty() { return Some(k) }
        let n = wide(KEY); let mut c = std::ptr::null_mut();
        unsafe {
            CredReadW(PCWSTR(n.as_ptr()), CRED_TYPE_GENERIC, None, &mut c).ok()?;
            let v = std::slice::from_raw_parts((*c).CredentialBlob, (*c).CredentialBlobSize as usize).to_vec();
            CredFree(c.cast()); String::from_utf8(v).ok().filter(|k| !k.is_empty())
        }
    }
    pub fn save_key(k: &str) -> bool {
        let (mut n, mut u) = (wide(KEY), wide("ChartOverlay")); let mut b = k.as_bytes().to_vec();
        unsafe {
            if k.is_empty() { let _ = CredDeleteW(PCWSTR(n.as_ptr()), CRED_TYPE_GENERIC, None); return true }
            let c = CREDENTIALW { Type: CRED_TYPE_GENERIC, TargetName: PWSTR(n.as_mut_ptr()), CredentialBlobSize: b.len() as u32, CredentialBlob: b.as_mut_ptr(), Persist: CRED_PERSIST_LOCAL_MACHINE, UserName: PWSTR(u.as_mut_ptr()), ..Default::default() };
            CredWriteW(&c, 0).is_ok()
        }
    }
}

pub mod process {
    use crate::ai::Ai; use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};
    use windows::Win32::{Foundation::CloseHandle, System::Threading::{GetCurrentProcess, IsWow64Process2, OpenProcess, PROCESS_TERMINATE, TerminateProcess}};
    /// Claude Code 가 윈도우에서 실행 환경을 찾을 때 쓰는 값은 남긴다
    pub const KEEP_ENV: &[&str] = &["CLAUDE_CODE_GIT_BASH_PATH", "CLAUDE_CONFIG_DIR"];
    pub fn find_cli(ai: Ai) -> Option<String> {
        let env = |k: &str| PathBuf::from(std::env::var_os(k).unwrap_or_default());
        let (npm, local, n) = (env("APPDATA").join("npm"), env("LOCALAPPDATA"), ai.program());
        let mut v = match ai {
            Ai::Claude => vec![env("USERPROFILE").join(r".local\bin\claude.exe"), npm.join(r"node_modules\@anthropic-ai\claude-code\bin\claude.exe")],
            Ai::Gpt => vec![local.join(r"Programs\OpenAI\Codex\bin\codex.exe")],
            Ai::Gemini => vec![local.join(r"agy\bin\agy.exe")],
        };
        v.push(local.join(format!(r"Microsoft\WinGet\Links\{n}.exe")));
        for d in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) { v.push(d.join(format!("{n}.exe"))); v.push(d.join(format!("{n}.cmd"))) }
        v.push(npm.join(format!("{n}.cmd")));
        v.into_iter().find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned())
    }
    pub fn prepare(c: &mut Command, prompt: &str) -> Result<(), String> {
        // 여러 줄 글은 윈도우 명령줄로 안전하게 넘길 수 없어 파일로 준다
        let f = super::settings::dir().join("prompt.md");
        std::fs::write(&f, prompt).map_err(|e| format!("설정 폴더에 쓸 수 없습니다: {e}"))?;
        c.arg("--system-prompt-file").arg(f).creation_flags(0x0800_0000); Ok(())   // 검은 콘솔 창을 띄우지 않는다
    }
    /// 검은 콘솔 창을 띄우지 않는다
    pub fn quiet(c: &mut Command) { c.creation_flags(0x0800_0000); }
    fn system(p: &str) -> PathBuf { PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32").join(p) }
    /// 각 회사의 공식 설치 프로그램
    pub fn installer(ai: Ai) -> Command {
        let url = match ai { Ai::Claude => "https://claude.ai/install.ps1", Ai::Gpt => "https://chatgpt.com/codex/install.ps1", Ai::Gemini => "https://antigravity.google/cli/install.ps1" };
        let mut c = Command::new(system(r"WindowsPowerShell\v1.0\powershell.exe")); c.args(["-NoProfile", "-NonInteractive"]);
        // OpenAI 가 안내하는 공식 설치 명령에 들어 있는 값이다. 이 설치 프로그램에만 쓰이고 PC 설정은 바꾸지 않는다.
        if ai == Ai::Gpt { c.args(["-ExecutionPolicy", "ByPass"]); }
        c.args(["-Command", &format!("[Net.ServicePointManager]::SecurityProtocol = 'Tls12'; $ErrorActionPreference = 'Stop'; irm {url} | iex")]).env("CODEX_NON_INTERACTIVE", "1");
        // PowerShell 7 에서 이 앱을 켜면 그쪽 모듈 폴더를 물려받아 설치 프로그램이 쓰는 기본 명령을 찾지 못한다
        c.env_remove("PSModulePath");
        if arm() { c.env("PROCESSOR_ARCHITECTURE", "ARM64"); }
        c
    }
    /// ARM 윈도우에서 변환되어 돌고 있는지. 설치 프로그램이 이 PC 에 맞는 파일을 고르게 한다.
    fn arm() -> bool { let (mut a, mut b) = Default::default(); unsafe { IsWow64Process2(GetCurrentProcess(), &mut a, Some(&mut b)).is_ok() && b.0 == 0xAA64 } }
    pub fn group(_c: &mut Command) {}
    /// 딸린 프로그램까지 멈춘다
    pub fn kill_tree(pid: u32) { let _ = Command::new(system("taskkill.exe")).args(["/T", "/F", "/PID", &pid.to_string()]).creation_flags(0x0800_0000).output(); }
    pub fn kill(pid: u32) { unsafe { if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) { let _ = TerminateProcess(h, 1); let _ = CloseHandle(h); } } }
    pub fn tls() -> ureq::tls::TlsConfig { ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build() }
}

/// 할 일을 다 마친 뒤 프로그램을 끝낸다. 그냥 끝내면 Direct2D 가 먼저 내려간 뒤 그 물건을 치우려다 오류로 끝난다.
pub fn leave() { use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess}; unsafe { let _ = TerminateProcess(GetCurrentProcess(), 0); } }

/// 개발용: 이미 떠 있는 창 위에 그림만 붙여 본다
pub fn test_app(f: impl FnOnce()) { ui::test_loop(f) }
