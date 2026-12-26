//! 권한 허용이 필요해 막혔을 때 사용자에게 허용하는 방법을 알려 준다. 앱이 대신 허용하지 않는다.
use crate::ai::Ai;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Need { /** 화면 캡처 */ Screen, /** AI 가 파일이나 명령을 쓰겠다고 함 */ Tool, /** 맥 키체인 */ Keychain, /** 운영체제나 보안 프로그램이 실행을 막음 */ Blocked, /** 계정이나 조직에서 막음 */ Account, /** 약관 확인 */ Terms }

/// AI 의 도구 허용 요청을 거절해 분석이 끝나지 않았을 때 쓰는 오류 글
pub const REFUSED: &str = "도구 허용 요청을 거절함";

/// 오류 글에서 무엇을 허용해야 하는지 찾는다. 권한 문제가 아니면 없다.
pub fn find(raw: &str) -> Option<Need> {
    let l = raw.to_lowercase(); let has = |k: &[&str]| k.iter().any(|k| l.contains(k));
    if has(&[REFUSED]) { Some(Need::Tool) }
    else if has(&["keychain", "user interaction is not allowed", "errsecinteraction"]) { Some(Need::Keychain) }
    else if has(&["permission_denied", "by your organization", "organization has disabled", "not enabled for your organization", "by your admin", "contact your admin", "administrator has"]) { Some(Need::Account) }
    else if l.contains("accept") && l.contains("terms") { Some(Need::Terms) }
    else if has(&["permission denied", "operation not permitted", "access is denied", "access denied", "액세스가 거부", "os error 5)", "os error 13)", "os error 225)", "os error 1260)", "running scripts is disabled", "eacces", "eperm"]) { Some(Need::Blocked) }
    else { None }
}

impl Need {
    /// 조작 창에 보일 두 줄
    pub fn brief(self, ai: Ai) -> (String, String) {
        let (a, b) = match self {
            Need::Screen => ("화면을 볼 권한이 필요합니다".into(), "허용 방법을 눌러 확인해 주세요"),
            Need::Tool => (format!("{} 쪽의 허용 요청을 거절했습니다", ai.name()), "분석에는 필요 없는 권한입니다. 허용 방법을 봐 주세요"),
            Need::Keychain => ("키체인 허용이 필요합니다".into(), "허용 방법을 눌러 확인해 주세요"),
            Need::Blocked => (format!("{} 실행이 막혔습니다", ai.tool()), "허용 방법을 눌러 확인해 주세요"),
            Need::Account => ("이 계정에는 사용 권한이 없습니다".into(), "허용 방법을 눌러 확인해 주세요"),
            Need::Terms => (format!("{} 약관을 확인해야 합니다", ai.tool()), "허용 방법을 눌러 확인해 주세요"),
        }; (a, b.into())
    }
    /// 차례대로 할 일
    pub fn steps(self, ai: Ai) -> String {
        let (tool, win) = (ai.tool(), cfg!(windows));
        match self {
            Need::Screen if win => "차트 창의 화면을 받지 못하게 막혀 있습니다.\n\n1. 차트 프로그램을 관리자 권한으로 켰다면, 끄고 보통 방법으로 다시 켭니다.\n2. 보안 프로그램에 화면 캡처 방지 기능이 있으면 그 프로그램의 안내를 확인합니다. 증권 프로그램이 스스로 막은 창은 볼 수 없습니다.\n3. 회사 컴퓨터라면 관리자에게 화면 캡처 허용을 요청합니다.\n4. 화면공유 시작을 다시 누릅니다.".into(),
            Need::Screen => "1. 시스템 설정 > 개인정보 보호 및 보안 > 화면 및 시스템 오디오 녹음을 엽니다.\n2. 목록에서 차트 오버레이를 켭니다. 없으면 + 를 눌러 이 앱을 고릅니다.\n3. 이 앱을 종료했다가 다시 열고 화면공유 시작을 누릅니다.".into(),
            Need::Tool => format!("{}가 분석하다가 파일이나 명령을 쓰게 해 달라고 했고, 이 앱이 거절했습니다. 차트 분석에는 화면 그림만 있으면 되므로 허용하지 않아도 됩니다.\n\n1. 지금 분석을 다시 누릅니다.\n2. 계속 나오면 점 세 개(…) 메뉴에서 다른 모델이나 다른 AI를 고릅니다.", if ai == Ai::Claude { "Claude" } else { ai.name() }),
            Need::Keychain => format!("{tool}가 로그인 정보를 키체인에서 읽지 못했습니다.\n\n1. 이 앱을 종료했다가 다시 엽니다.\n2. 키체인 접근을 묻는 macOS 창이 나오면, 요청한 프로그램이 {tool} 이나 차트 오버레이인지 확인합니다.\n3. 맞으면 맥 로그인 암호를 넣고 항상 허용을 누릅니다. 암호는 macOS 창에만 넣고, 이 앱은 받지 않습니다.\n4. 창이 나오지 않으면 로그인을 다시 합니다."),
            Need::Blocked if win => format!("윈도우나 보안 프로그램이 {tool} 실행을 막았습니다.\n\n1. Windows 보안 > 바이러스 및 위협 방지 > 보호 기록을 엽니다.\n2. 막힌 항목이 {tool} 공식 설치 파일이 맞는지 확인하고, 맞을 때만 허용합니다. 보안 기능 전체를 끄지는 마세요.\n3. 다른 백신을 쓰면 그 프로그램의 차단 기록에서 같은 방법으로 확인합니다.\n4. 회사 컴퓨터라면 관리자에게 허용을 요청합니다.\n5. 이 앱에서 다시 시도합니다."),
            Need::Blocked => format!("macOS가 {tool} 실행이나 파일 쓰기를 막았습니다.\n\n1. 시스템 설정 > 개인정보 보호 및 보안을 열고 맨 아래쪽을 봅니다.\n2. {tool} 가 차단되었다는 글이 있으면 그래도 열기를 누릅니다.\n3. 글이 없으면 설치 안내를 보고 {tool} 를 다시 설치합니다.\n4. 회사 맥이라면 관리자에게 허용을 요청합니다.\n5. 이 앱에서 다시 시도합니다."),
            Need::Account => format!("로그인은 되었지만 이 계정으로는 {tool} 를 쓸 수 없습니다.\n\n1. 회사나 학교 계정이면 관리자에게 {tool} 사용을 허용해 달라고 요청합니다.\n2. 개인 계정이면 요금제에 {tool} 사용이 들어 있는지 확인합니다.\n3. 다른 계정이 있으면 그 계정으로 다시 로그인하거나, 조작 창에서 다른 AI를 고릅니다."),
            Need::Terms => format!("{tool} 를 처음 쓸 때 약관을 직접 확인해야 합니다. 이 앱이 대신 동의하지 않습니다.\n\n1. {}\n2. {} 라고 치고 엔터를 누릅니다.\n3. 나오는 약관을 읽고 직접 고릅니다.\n4. 이 앱에서 다시 시도합니다.", if win { "시작 메뉴에서 PowerShell 을 엽니다." } else { "응용 프로그램 > 유틸리티 > 터미널을 엽니다." }, ai.program()),
        }
    }
    /// (단추 이름, 열 곳). 열어 줄 곳이 없으면 확인만 한다.
    pub fn place(self, ai: Ai) -> (&'static str, Option<&'static str>) {
        match self {
            Need::Screen if !cfg!(windows) => ("설정 열기", Some("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")),
            Need::Blocked if cfg!(windows) => ("Windows 보안 열기", Some("windowsdefender://threat")),
            Need::Blocked => ("설정 열기", Some("x-apple.systempreferences:com.apple.preference.security")),
            Need::Account | Need::Terms => ("안내 열기", Some(ai.guide())),
            _ => ("확인", None),
        }
    }
}

/// 메뉴에서 언제든 볼 수 있는 전체 안내
pub fn overview(ai: Ai) -> String {
    let first = if cfg!(windows) { "• 앱을 처음 열 때: \"Windows의 PC 보호\"가 나오면, 공식 배포 페이지에서 받은 파일인지 확인한 뒤 추가 정보 > 실행을 누릅니다.\n\n• 화면공유: 앱의 목록에서 차트 창을 고르면 됩니다. 따로 켤 권한은 없습니다." }
        else { "• 앱을 처음 열 때: 막히면 공식 배포 페이지에서 받은 파일인지 확인한 뒤, 시스템 설정 > 개인정보 보호 및 보안 맨 아래에서 그래도 열기를 누릅니다.\n\n• 화면공유: macOS 창에서 차트 창을 고르면 그 창만 허용됩니다. 화면 녹음 권한을 따로 켜 달라고 나오면 같은 설정의 화면 및 시스템 오디오 녹음에서 이 앱을 켭니다.\n\n• 키체인: 접근을 묻는 창이 나오면 요청한 프로그램이 맞는지 확인하고 항상 허용을 누릅니다." };
    format!("{first}\n\n• {} 로그인: 브라우저에서 본인 계정으로 로그인하고 연결을 승인합니다.\n\n• 파일과 명령: 분석에는 필요하지 않습니다. AI가 허용을 요청하면 이 앱이 거절합니다.\n\n그 밖에 막히는 것이 있으면 조작 창에 허용 방법 단추가 나옵니다.", ai.account())
}

#[cfg(test)]
mod tests {
    use super::*; use crate::ai::ALL;
    #[test] fn needs_are_found() {
        for (raw, n) in [(REFUSED, Some(Need::Tool)), ("security: User interaction is not allowed.", Some(Need::Keychain)), ("Permission denied (os error 13)", Some(Need::Blocked)), ("액세스가 거부되었습니다. (os error 5)", Some(Need::Blocked)),
            ("PERMISSION_DENIED: Gemini is not enabled", Some(Need::Account)), ("This model has been disabled by your organization", Some(Need::Account)), ("Please accept the Terms of Service to continue", Some(Need::Terms)),
            ("Connection reset by peer (os error 54)", None), ("Not logged in", None), ("violates our usage policy", None), ("You've hit your session limit", None)] { assert_eq!(find(raw), n, "{raw}") }
    }
    #[test] fn every_need_has_steps() { for a in ALL { for n in [Need::Screen, Need::Tool, Need::Keychain, Need::Blocked, Need::Account, Need::Terms] { assert!(n.steps(a).contains("1. ")); assert!(!n.brief(a).0.is_empty()); assert!(!n.place(a).0.is_empty()) } assert!(overview(a).contains(a.account())) } }
}
