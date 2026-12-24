use super::access;
use picagil::tr;
use std::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    Win32::Networking::WinHttp::*,
    core::{HSTRING, PCWSTR, w},
};

pub(super) struct Response {
    pub status: u32,
    pub bytes: Vec<u8>,
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, String> {
        if raw.is_null() {
            Err(access().into())
        } else {
            Ok(Self(raw))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

fn append(
    bytes: &mut Vec<u8>,
    chunk: &[u8],
    limit: usize,
) -> Result<(), String> {
    if chunk.len() > limit.saturating_sub(bytes.len()) {
        return Err(tr!(
            "업데이트 응답이 예상 크기를 초과했습니다.",
            "The update response is larger than expected.",
            "更新の応答が想定サイズを超えました。",
            "更新响应超出预期大小。"
        )
        .into());
    }
    bytes.extend_from_slice(chunk);
    Ok(())
}

pub(super) fn get(
    path: &str,
    binary: bool,
    limit: usize,
    cancelled: &AtomicBool,
) -> Result<Response, String> {
    let check = || {
        if cancelled.load(Ordering::Relaxed) {
            Err(tr!(
                "업데이트를 취소했습니다.",
                "The update was cancelled.",
                "更新をキャンセルしました。",
                "已取消更新。"
            ))
        } else {
            Ok(())
        }
    };
    let failed = |_: windows::core::Error| access();
    check()?;
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("Picagil"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 10000, 10000, 10000, 15000)
            .map_err(failed)?;
        let connection = Handle::new(WinHttpConnect(
            session.0,
            w!("api.github.com"),
            443,
            0,
        ))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        // 공개 API 호출에 Windows 인증 정보나 쿠키를 보내지 않는다.
        let disabled = WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&disabled.to_ne_bytes()),
        )
        .map_err(failed)?;
        // 자산 요청은 GitHub의 HTTPS 다운로드 호스트로 연결될 수 있다.
        let redirect = if binary {
            WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP
        } else {
            WINHTTP_OPTION_REDIRECT_POLICY_NEVER
        };
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&redirect.to_ne_bytes()),
        )
        .map_err(failed)?;
        let accept = if binary {
            "Accept: application/octet-stream\r\n"
        } else {
            "Accept: application/vnd.github+json\r\n"
        };
        let headers: Vec<u16> = accept.encode_utf16().collect();
        check()?;
        WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0)
            .map_err(failed)?;
        WinHttpReceiveResponse(request.0, ptr::null_mut()).map_err(failed)?;
        let mut status = 0u32;
        let mut length = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(ptr::from_mut(&mut status).cast()),
            &mut length,
            ptr::null_mut(),
        )
        .map_err(failed)?;
        let mut bytes = Vec::new();
        if status == 200 {
            let mut buf = [0u8; 32768];
            loop {
                check()?;
                let mut n = 0;
                WinHttpReadData(
                    request.0,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut n,
                )
                .map_err(failed)?;
                if n == 0 {
                    break;
                }
                append(&mut bytes, &buf[..n as usize], limit)?;
            }
        }
        Ok(Response { status, bytes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_size_and_cancellation() {
        let mut data = vec![1];
        append(&mut data, &[2, 3], 3).unwrap();
        assert!(append(&mut data, &[4], 3).is_err());
        assert_eq!(data, [1, 2, 3]);
        assert!(get("/", false, 10, &AtomicBool::new(true)).is_err());
    }

    #[test]
    #[ignore = "공개 GitHub API 연결이 필요한 수동 시험"]
    fn public_repository_without_login() {
        let stop = AtomicBool::new(false);
        let repo = get(super::super::REPO, false, 1024 * 1024, &stop).unwrap();
        assert_eq!(repo.status, 200);
        let json: serde_json::Value =
            serde_json::from_slice(&repo.bytes).unwrap();
        assert_eq!(json["private"], false);
        assert_eq!(json["full_name"], "jinghaneyo/Picagil");
        let (path, limit) = super::super::Request::Latest.endpoint();
        let latest = get(&path, false, limit, &stop).unwrap();
        assert!(matches!(latest.status, 200 | 404), "HTTP {}", latest.status);
        if latest.status == 200 {
            super::super::release(&latest.bytes).unwrap();
        }
        println!(
            "공개 저장소 HTTP {}, 최신 릴리스 HTTP {}",
            repo.status, latest.status
        );
    }
}
