use crate::{
    record_dialog::{Dialog, enable, label, modal},
    update_install::{self, InstalledUpdate},
};
use picagil::{i18n, tr, trf};
use serde_json::Value;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    Win32::{Foundation::HWND, UI::WindowsAndMessaging::*},
    core::HSTRING,
};

#[path = "update_http.rs"]
mod http;

const REPO: &str = "/repos/jinghaneyo/Picagil";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_SIZE: usize = 32 * 1024 * 1024;
fn access() -> &'static str {
    tr!(
        "GitHub에 연결할 수 없습니다. 인터넷 연결을 확인한 뒤 다시 시도하세요.",
        "Couldn't connect to GitHub. Check your internet connection and try again.",
        "GitHub に接続できません。インターネット接続を確認して、もう一度お試しください。",
        "无法连接 GitHub。请检查网络连接后重试。"
    )
}
fn invalid() -> &'static str {
    tr!(
        "릴리스의 Picagil.exe 파일 정보 또는 SHA-256 값이 올바르지 않습니다.",
        "The release has invalid Picagil.exe file information or SHA-256 value.",
        "リリースの Picagil.exe のファイル情報または SHA-256 値が正しくありません。",
        "发布中的 Picagil.exe 文件信息或 SHA-256 值不正确。"
    )
}

struct Release {
    tag: String,
    version: [u16; 3],
    asset: u64,
    size: usize,
    digest: String,
}

pub(crate) fn version(s: &str) -> Result<[u16; 3], String> {
    let mut parts = s.split('.');
    let mut result = [0; 3];
    for item in &mut result {
        let part = parts.next().unwrap_or_default();
        *item = part
            .parse::<u16>()
            .ok()
            .filter(|v| v.to_string() == part)
            .ok_or(tr!(
                "정식 버전 형식은 v숫자.숫자.숫자입니다.",
                "A release version must look like v1.2.3.",
                "正式バージョンの形式は v数字.数字.数字 です。",
                "正式版本格式为 v数字.数字.数字。"
            ))?;
    }
    if parts.next().is_some() {
        return Err(tr!(
            "버전 번호에 추가 문자가 있습니다.",
            "The version number has extra characters.",
            "バージョン番号に余分な文字があります。",
            "版本号包含多余字符。"
        )
        .into());
    }
    Ok(result)
}

fn release(bytes: &[u8]) -> Result<Option<Release>, String> {
    let data: Value = serde_json::from_slice(bytes).map_err(|_| {
        tr!(
            "GitHub 응답을 확인할 수 없습니다.",
            "Couldn't read the GitHub response.",
            "GitHub の応答を確認できません。",
            "无法识别 GitHub 的响应。"
        )
    })?;
    if data["draft"] != false || data["prerelease"] != false {
        return Err(tr!(
            "정식 릴리스만 지원합니다.",
            "Only stable releases are supported.",
            "正式リリースのみサポートしています。",
            "仅支持正式发布版本。"
        )
        .into());
    }
    let tag = data["tag_name"].as_str().ok_or(tr!(
        "태그가 없습니다.",
        "The release has no tag.",
        "タグがありません。",
        "没有标签。"
    ))?;
    let next = version(tag.strip_prefix('v').ok_or(tr!(
        "v로 시작하는 버전 태그가 필요합니다.",
        "The version tag must start with v.",
        "v で始まるバージョンタグが必要です。",
        "版本标签必须以 v 开头。"
    ))?)?;
    if next <= version(CURRENT)? {
        return Ok(None);
    }
    let file = data["assets"]
        .as_array()
        .and_then(|assets| {
            assets.iter().find(|a| {
                a["name"] == "Picagil.exe" && a["state"] == "uploaded"
            })
        })
        .ok_or(tr!(
            "새 버전에 Picagil.exe 파일이 없습니다.",
            "The new version has no Picagil.exe file.",
            "新しいバージョンに Picagil.exe がありません。",
            "新版本中没有 Picagil.exe 文件。"
        ))?;
    let asset = file["id"]
        .as_u64()
        .filter(|n| *n != 0)
        .ok_or_else(invalid)?;
    let size = file["size"]
        .as_u64()
        .filter(|n| (1..=MAX_SIZE as u64).contains(n))
        .ok_or_else(invalid)? as usize;
    let digest = file["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(invalid)?;
    Ok(Some(Release {
        tag: tag.to_owned(),
        version: next,
        asset,
        size,
        digest: digest.to_ascii_lowercase(),
    }))
}

enum Request {
    Latest,
    AccessCheck,
    Download(Release),
}

impl Request {
    fn endpoint(&self) -> (String, usize) {
        match self {
            Self::Latest => (format!("{REPO}/releases/latest"), 1024 * 1024),
            Self::AccessCheck => (REPO.to_owned(), 1024 * 1024),
            Self::Download(r) => {
                (format!("{REPO}/releases/assets/{}", r.asset), r.size)
            }
        }
    }
}

struct Fetch {
    started: Instant,
    cancelled: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<http::Response, String>>>,
    request: Request,
}

impl Drop for Fetch {
    fn drop(&mut self) {
        // 창을 닫아도 진행 중인 네트워크 호출을 UI 스레드에서 기다리지 않는다.
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Fetch {
    fn start(request: Request) -> Result<Self, String> {
        let (path, limit) = request.endpoint();
        let binary = matches!(request, Request::Download(_));
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let worker = thread::Builder::new()
            .name("Picagil HTTPS".into())
            .spawn(move || http::get(&path, binary, limit, &stop))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            started: Instant::now(),
            cancelled,
            worker: Some(worker),
            request,
        })
    }

    fn poll(&mut self) -> Result<Option<http::Response>, String> {
        if self.started.elapsed() > Duration::from_secs(60) {
            return Err(tr!(
                "GitHub 응답 시간이 초과되었습니다.",
                "GitHub took too long to respond.",
                "GitHub の応答がタイムアウトしました。",
                "GitHub 响应超时。"
            )
            .into());
        }
        if !self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            return Ok(None);
        }
        self.worker
            .take()
            .unwrap()
            .join()
            .map_err(|_| access())?
            .map(Some)
    }
}

pub(crate) struct StartupCheck(Fetch);

impl StartupCheck {
    pub(crate) fn start() -> Result<Self, String> {
        Fetch::start(Request::Latest).map(Self)
    }

    pub(crate) fn poll(&mut self) -> Poll<Option<String>> {
        match self.0.poll() {
            Ok(None) => Poll::Pending,
            Ok(Some(http::Response { status: 200, bytes })) => {
                Poll::Ready(release(&bytes).ok().flatten().map(|r| r.tag))
            }
            _ => Poll::Ready(None),
        }
    }
}

struct Update {
    job: Option<Fetch>,
    offer: Option<Release>,
    installed: Option<(InstalledUpdate, String)>,
}

impl Update {
    fn poll(&mut self, h: HWND) -> Result<(), String> {
        let Some(job) = &mut self.job else {
            return Ok(());
        };
        let Some(http::Response { status, bytes }) = job.poll()? else {
            return Ok(());
        };
        match status {
            200 => {}
            404 if matches!(job.request, Request::Latest) => {
                self.job = Some(Fetch::start(Request::AccessCheck)?);
                return Ok(());
            }
            403 | 429 => {
                return Err(
                    tr!("GitHub 요청이 제한되었습니다. 잠시 후 다시 시도하세요.", "GitHub is limiting requests. Please try again later.", "GitHub へのリクエストが制限されました。しばらくしてからもう一度お試しください。", "GitHub 请求受限。请稍后重试。")
                        .into(),
                );
            }
            404 => {
                return Err(tr!(
                    "공개 저장소 또는 릴리스 파일을 찾을 수 없습니다.",
                    "Couldn't find the public repository or release file.",
                    "公開リポジトリまたはリリースファイルが見つかりません。",
                    "找不到公开仓库或发布文件。"
                )
                .into());
            }
            _ => {
                return Err(trf!(
                    "GitHub 요청에 실패했습니다. HTTP {status}",
                    "The GitHub request failed. HTTP {status}",
                    "GitHub へのリクエストに失敗しました。HTTP {status}",
                    "GitHub 请求失败。HTTP {status}"
                ));
            }
        }
        match &job.request {
            Request::AccessCheck => {
                label(
                    h,
                    1320,
                    tr!(
                        "등록된 정식 버전이 없습니다",
                        "No stable release yet",
                        "正式バージョンはまだありません",
                        "尚无正式版本"
                    ),
                );
                label(
                    h,
                    1330,
                    &trf!(
                        "현재 버전  v{CURRENT}\n첫 GitHub 릴리스가 게시된 후 다시 확인하세요.",
                        "Current version  v{CURRENT}\nCheck again after the first GitHub release is published.",
                        "現在のバージョン  v{CURRENT}\n最初の GitHub リリースの公開後にもう一度確認してください。",
                        "当前版本  v{CURRENT}\n请在首个 GitHub 版本发布后再次检查。"
                    ),
                );
            }
            Request::Latest => {
                self.offer = release(&bytes)?;
                if let Some(r) = &self.offer {
                    label(h, 1320, &format!("v{CURRENT}   →   {}", r.tag));
                    label(
                        h,
                        1330,
                        &trf!("Picagil.exe  ·  {:.2} MB\n현재 파일은 백업합니다.\n설치가 끝나면 재시작 여부를 선택할 수 있습니다.", "Picagil.exe  ·  {:.2} MB\nThe current file will be backed up.\nYou can choose whether to restart after installation.", "Picagil.exe  ·  {:.2} MB\n現在のファイルはバックアップされます。\nインストール後に再起動するか選択できます。", "Picagil.exe  ·  {:.2} MB\n当前文件将会备份。\n安装完成后可选择是否重启。";
                            r.size as f64 / 1048576.
                        ),
                    );
                    enable(h, IDOK.0, true);
                } else {
                    label(
                        h,
                        1320,
                        tr!(
                            "최신 버전을 사용 중입니다",
                            "You have the latest version",
                            "最新バージョンを使用しています",
                            "当前已是最新版本"
                        ),
                    );
                    label(
                        h,
                        1330,
                        &trf!(
                            "현재 버전  v{CURRENT}",
                            "Current version  v{CURRENT}",
                            "現在のバージョン  v{CURRENT}",
                            "当前版本  v{CURRENT}"
                        ),
                    );
                }
            }
            Request::Download(r) => {
                if bytes.len() != r.size {
                    return Err(invalid().into());
                }
                let installed =
                    update_install::install(&bytes, &r.digest, r.version)?;
                self.installed = Some((installed, r.tag.clone()));
            }
        }
        self.job = None;
        Ok(())
    }

    fn step(&mut self, h: HWND, msg: u32, id: usize) -> Result<(), String> {
        match msg {
            WM_INITDIALOG => {
                enable(h, IDOK.0, false);
                label(
                    h,
                    1330,
                    &trf!(
                        "현재 버전  v{CURRENT}\nGitHub  ·  jinghaneyo/Picagil",
                        "Current version  v{CURRENT}\nGitHub  ·  jinghaneyo/Picagil",
                        "現在のバージョン  v{CURRENT}\nGitHub  ·  jinghaneyo/Picagil",
                        "当前版本  v{CURRENT}\nGitHub  ·  jinghaneyo/Picagil"
                    ),
                );
                if unsafe { SetTimer(Some(h), 1, 120, None) } == 0 {
                    return Err(tr!(
                        "업데이트 창을 초기화하지 못했습니다.",
                        "Couldn't initialize the update window.",
                        "更新ウィンドウを初期化できませんでした。",
                        "无法初始化更新窗口。"
                    )
                    .into());
                }
                self.job = Some(Fetch::start(Request::Latest)?);
            }
            WM_TIMER if id == 1 => self.poll(h)?,
            WM_COMMAND if (id & 65535) == IDOK.0 as usize => {
                let Some(r) = self.offer.take() else {
                    return Ok(());
                };
                enable(h, IDOK.0, false);
                if unsafe { SetTimer(Some(h), 1, 120, None) } == 0 {
                    return Err(tr!(
                        "다운로드 타이머를 만들 수 없습니다.",
                        "Couldn't create the download timer.",
                        "ダウンロードタイマーを作成できません。",
                        "无法创建下载计时器。"
                    )
                    .into());
                }
                label(
                    h,
                    1320,
                    tr!(
                        "새 버전 다운로드 중…",
                        "Downloading the new version…",
                        "新しいバージョンをダウンロード中…",
                        "正在下载新版本…"
                    ),
                );
                label(
                    h,
                    1330,
                    tr!(
                        "다운로드가 끝나면 파일을 검증한 뒤 교체합니다.\n창을 닫으면 다운로드가 취소됩니다.",
                        "The file will be verified and replaced after the download.\nClosing this window cancels the download.",
                        "ダウンロード後にファイルを検証して置き換えます。\nウィンドウを閉じるとダウンロードはキャンセルされます。",
                        "下载完成后将验证并替换文件。\n关闭窗口会取消下载。"
                    ),
                );
                self.job = Some(Fetch::start(Request::Download(r))?);
            }
            _ => {}
        }
        Ok(())
    }
}

impl Dialog for Update {
    fn event(&mut self, h: HWND, msg: u32, id: usize) -> Result<bool, String> {
        if matches!(msg, WM_CLOSE | WM_DISPLAYCHANGE)
            || (msg == WM_COMMAND && (id & 65535) == IDCANCEL.0 as usize)
        {
            return Ok(true);
        }
        if let Err(error) = self.step(h, msg, id) {
            self.job = None;
            label(
                h,
                1320,
                &trf!(
                    "업데이트 확인 필요  ·  v{CURRENT}",
                    "Update needs attention  ·  v{CURRENT}",
                    "更新を確認してください  ·  v{CURRENT}",
                    "更新需要确认  ·  v{CURRENT}"
                ),
            );
            // 영어는 글자 폭이 좁아 같은 영역에 두 배까지 들어간다.
            let limit = if i18n::current() == i18n::Lang::En {
                210
            } else {
                105
            };
            if error.chars().count() > limit {
                label(
                    h,
                    1330,
                    tr!(
                        "파일 교체 중 오류가 발생했습니다. 안내에 따라 백업을 확인하세요.",
                        "An error occurred while replacing the file. Follow the message to check the backup.",
                        "ファイルの置き換え中にエラーが発生しました。案内に従ってバックアップを確認してください。",
                        "替换文件时出错。请按提示检查备份。"
                    ),
                );
                unsafe {
                    MessageBoxW(
                        Some(h),
                        &HSTRING::from(error),
                        &HSTRING::from(tr!(
                            "Picagil · 업데이트",
                            "Picagil · Update",
                            "Picagil · 更新",
                            "Picagil · 更新"
                        )),
                        MB_OK | MB_ICONERROR,
                    );
                }
            } else {
                label(h, 1330, &error);
            }
        }
        if self.job.is_none() {
            unsafe {
                let _ = KillTimer(Some(h), 1);
            }
        }
        Ok(self.installed.is_some())
    }
}

pub fn show(owner: HWND) -> Result<Option<InstalledUpdate>, String> {
    let mut update = Update {
        job: None,
        offer: None,
        installed: None,
    };
    modal(Some(owner), 106, &mut update)?;
    let Some((installed, tag)) = update.installed else {
        return Ok(None);
    };
    let choice = unsafe {
        MessageBoxW(
            Some(owner),
            &HSTRING::from(trf!(
                "{tag} 업데이트가 완료되었습니다.\n\n지금 Picagil을 재시작하시겠습니까?\n재시작하면 현재 편집 내용은 사라집니다.",
                "{tag} has been installed.\n\nRestart Picagil now?\nRestarting discards your current edits.",
                "{tag} への更新が完了しました。\n\nPicagil を今すぐ再起動しますか？\n再起動すると現在の編集内容は失われます。",
                "已更新到 {tag}。\n\n现在重启 Picagil 吗？\n重启后当前编辑内容将丢失。"
            )),
            &HSTRING::from(tr!(
                "Picagil · 업데이트 완료",
                "Picagil · Update complete",
                "Picagil · 更新完了",
                "Picagil · 更新完成"
            )),
            MB_YESNO | MB_ICONINFORMATION | MB_DEFBUTTON2,
        )
    };
    Ok((choice == IDYES).then_some(installed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn fixture() -> Value {
        json!({"tag_name":"v9.10.0","draft":false,"prerelease":false,"assets":[{"name":"Picagil.exe","id":42,"size":1234,"state":"uploaded","digest":format!("sha256:{}","a".repeat(64))}]})
    }

    #[test]
    fn startup_check_only_reports_installable_new_releases() {
        let mut current = fixture();
        current["tag_name"] = json!(format!("v{CURRENT}"));
        let mut invalid = fixture();
        invalid["assets"] = json!([]);
        for (status, data, expected) in [
            (200, fixture(), Some("v9.10.0")),
            (200, current, None),
            (200, invalid, None),
            (429, fixture(), None),
        ] {
            let mut check = StartupCheck(Fetch {
                started: Instant::now(),
                cancelled: Arc::new(AtomicBool::new(false)),
                worker: Some(thread::spawn(move || {
                    Ok(http::Response {
                        status,
                        bytes: data.to_string().into_bytes(),
                    })
                })),
                request: Request::Latest,
            });
            loop {
                if let Poll::Ready(tag) = check.poll() {
                    assert_eq!(tag.as_deref(), expected);
                    break;
                }
                thread::yield_now();
            }
        }
    }
    #[test]
    fn accepts_only_newer_stable_versions() {
        assert!(version("1.10.0").unwrap() > version("1.9.0").unwrap());
        let mut data = fixture();
        assert_eq!(
            release(data.to_string().as_bytes()).unwrap().unwrap().asset,
            42
        );
        for tag in [format!("v{CURRENT}"), "v0.0.1".into()] {
            data["tag_name"] = json!(tag);
            assert!(release(data.to_string().as_bytes()).unwrap().is_none());
        }
        for tag in ["v1.2.3-beta", "v1.2", "v01.2.3", "v1.2.3/other", "9.9.9"] {
            data["tag_name"] = json!(tag);
            assert!(release(data.to_string().as_bytes()).is_err());
        }
    }
    #[test]
    fn rejects_invalid_release_metadata() {
        for key in ["draft", "prerelease"] {
            let mut data = fixture();
            data[key] = json!(true);
            assert!(release(data.to_string().as_bytes()).is_err());
        }
        for (key, value) in [
            ("size", json!(MAX_SIZE + 1)),
            ("digest", json!("sha256:bad")),
            ("id", json!(-1)),
            ("name", json!("other.exe")),
        ] {
            let mut data = fixture();
            data["assets"][0][key] = value;
            assert!(release(data.to_string().as_bytes()).is_err());
        }
    }
}
