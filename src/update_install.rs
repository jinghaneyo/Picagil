use picagil::{tr, trf};
use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use windows::Win32::Storage::FileSystem::{
    FILE_SHARE_READ, GetFileVersionInfoSizeW, GetFileVersionInfoW, MoveFileW,
    VS_FIXEDFILEINFO, VerQueryValueW,
};
use windows::core::{PCWSTR, w};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

pub struct InstalledUpdate {
    path: PathBuf,
    digest: String,
    size: usize,
}

impl InstalledUpdate {
    pub fn restart(self) -> Result<(), String> {
        // 사용자 응답을 기다리는 동안 파일이 바뀌었는지 확인하고 실행까지 잠금을 유지한다.
        let mut locked = read_locked(&self.path)?;
        let mut bytes = Vec::new();
        (&mut locked)
            .take(self.size as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| {
                trf!(
                    "재시작할 실행 파일을 읽지 못했습니다. {error}",
                    "Couldn't read the program file to restart. {error}",
                    "再起動する実行ファイルを読み取れませんでした。{error}",
                    "无法读取要重启的程序文件。{error}"
                )
            })?;
        if bytes.len() != self.size
            || validate_digest(&bytes, &self.digest).is_err()
        {
            return Err(tr!(
                "교체된 실행 파일이 변경되었습니다.",
                "The updated program file has been changed.",
                "置き換えた実行ファイルが変更されています。",
                "替换后的程序文件已被更改。"
            )
            .into());
        }
        Command::new(&self.path)
            .spawn()
            .map_err(|error| error.to_string())?;
        drop(locked);
        Ok(())
    }
}

/// 공식 릴리스에서 받은 실행 파일을 검증하고 현재 실행 파일을 교체한다.
/// 백업은 실행 파일 옆의 `<실행파일명>.update-<고유값>.bak`에 보존한다.
/// 경로 이동 직전에는 검증 핸들을 닫아야 하므로 사용자 소유 폴더에서 사용한다.
pub fn install(
    bytes: &[u8],
    digest: &str,
    version: [u16; 3],
) -> Result<InstalledUpdate, String> {
    validate_digest(bytes, digest)?;
    validate_pe(bytes)?;
    let current = std::env::current_exe().map_err(|error| {
        trf!(
            "현재 실행 파일 경로를 확인하지 못했습니다: {error}",
            "Couldn't find the current program path: {error}",
            "現在の実行ファイルのパスを確認できませんでした: {error}",
            "无法确认当前程序路径：{error}"
        )
    })?;
    let mut staged = StagedFile::create(&current)?;
    staged.write(bytes)?;

    // 쓰기 핸들을 닫은 뒤 쓰기·삭제 공유를 허용하지 않는 핸들로 디스크 내용을 검증한다.
    let mut locked = read_locked(&staged.path)?;
    let mut saved = Vec::new();
    (&mut locked)
        .take(bytes.len() as u64 + 1)
        .read_to_end(&mut saved)
        .map_err(|error| {
            trf!(
                "업데이트 임시 파일을 읽지 못했습니다: {error}",
                "Couldn't read the temporary update file: {error}",
                "更新用の一時ファイルを読み取れませんでした: {error}",
                "无法读取更新临时文件：{error}"
            )
        })?;
    if saved.len() != bytes.len() {
        return Err(tr!(
            "저장된 업데이트 파일의 크기가 다릅니다.",
            "The saved update file has the wrong size.",
            "保存された更新ファイルのサイズが異なります。",
            "已保存的更新文件大小不符。"
        )
        .into());
    }
    validate_digest(&saved, digest)?;
    validate_pe(&saved)?;
    let expected = [version[0], version[1], version[2], 0];
    if file_version(&staged.path)? != expected {
        return Err(tr!(
            "업데이트 파일의 버전이 릴리스 버전과 다릅니다.",
            "The update file version doesn't match the release.",
            "更新ファイルのバージョンがリリースと異なります。",
            "更新文件的版本与发布版本不符。"
        )
        .into());
    }

    let current_lock = read_locked(&current)?;
    if file_version(&current)? >= expected {
        return Err(
            tr!("디스크에 같거나 더 최신 버전이 있습니다. 프로그램을 다시 실행해 주세요.", "The same or a newer version is already on disk. Please restart the program.", "同じか新しいバージョンがすでにディスクにあります。プログラムを再起動してください。", "磁盘上已有相同或更新的版本。请重新运行程序。").into(),
        );
    }
    drop(current_lock);
    drop(locked);

    replace_with_backup(&current, &staged.path, move_no_replace)?;
    staged.owned = false;
    Ok(InstalledUpdate {
        path: current,
        digest: digest.to_owned(),
        size: bytes.len(),
    })
}

fn validate_digest(bytes: &[u8], digest: &str) -> Result<(), String> {
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(tr!(
            "릴리스 SHA-256 값의 형식이 올바르지 않습니다.",
            "The release SHA-256 value is malformed.",
            "リリースの SHA-256 値の形式が正しくありません。",
            "发布的 SHA-256 值格式不正确。"
        )
        .into());
    }
    if format!("{:x}", Sha256::digest(bytes)) != digest {
        return Err(tr!(
            "업데이트 파일의 SHA-256 값이 일치하지 않습니다.",
            "The update file's SHA-256 value doesn't match.",
            "更新ファイルの SHA-256 値が一致しません。",
            "更新文件的 SHA-256 值不匹配。"
        )
        .into());
    }
    Ok(())
}

fn validate_pe(bytes: &[u8]) -> Result<(), String> {
    let invalid = || {
        tr!(
            "업데이트 파일이 올바른 Windows x64 실행 파일이 아닙니다.",
            "The update file isn't a valid Windows x64 program.",
            "更新ファイルは有効な Windows x64 実行ファイルではありません。",
            "更新文件不是有效的 Windows x64 程序。"
        )
        .to_string()
    };
    if bytes.get(..2) != Some(b"MZ") {
        return Err(invalid());
    }
    let offset = bytes.get(0x3c..0x40).ok_or_else(invalid)?;
    let offset = u32::from_le_bytes(offset.try_into().unwrap()) as usize;
    let header = bytes
        .get(offset..)
        .filter(|_| offset >= 0x40)
        .and_then(|tail| tail.get(..24))
        .ok_or_else(invalid)?;
    let optional_size =
        u16::from_le_bytes(header[20..22].try_into().unwrap()) as usize;
    let characteristics =
        u16::from_le_bytes(header[22..24].try_into().unwrap());
    let optional = bytes
        .get(offset + 24..)
        .and_then(|tail| tail.get(..optional_size))
        .ok_or_else(invalid)?;
    if &header[..4] != b"PE\0\0"
        || header[4..6] != [0x64, 0x86]
        || optional_size < 112
        || optional.get(..2) != Some(&[0x0b, 0x02])
        || characteristics & 0x0002 == 0
        || characteristics & 0x2000 != 0
    {
        return Err(invalid());
    }
    Ok(())
}

fn read_locked(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(path)
        .map_err(|error| {
            trf!(
                "검증용 파일을 잠그지 못했습니다: {error}",
                "Couldn't lock the file for verification: {error}",
                "検証用ファイルをロックできませんでした: {error}",
                "无法锁定待验证的文件：{error}"
            )
        })
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn file_version(path: &Path) -> Result<[u16; 4], String> {
    let path = wide_path(path);
    let invalid = || {
        tr!(
            "실행 파일의 Picagil 버전 정보를 확인하지 못했습니다.",
            "Couldn't verify the program's Picagil version information.",
            "実行ファイルの Picagil バージョン情報を確認できませんでした。",
            "无法确认程序文件的 Picagil 版本信息。"
        )
        .to_string()
    };
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(path.as_ptr()), None) };
    if size == 0 {
        return Err(invalid());
    }
    let mut data = vec![0u8; size as usize];
    unsafe {
        GetFileVersionInfoW(
            PCWSTR(path.as_ptr()),
            None,
            size,
            data.as_mut_ptr().cast(),
        )
        .map_err(|error| {
            trf!(
                "실행 파일 버전 정보를 읽지 못했습니다: {error}",
                "Couldn't read the program version information: {error}",
                "実行ファイルのバージョン情報を読み取れませんでした: {error}",
                "无法读取程序文件的版本信息：{error}"
            )
        })?;
    }
    let mut pointer: *mut c_void = std::ptr::null_mut();
    let mut length = 0u32;
    let found = unsafe {
        VerQueryValueW(
            data.as_ptr().cast(),
            w!("\\"),
            &mut pointer,
            &mut length,
        )
    };
    if !found.as_bool()
        || (length as usize) < size_of::<VS_FIXEDFILEINFO>()
        || !in_buffer(&data, pointer, size_of::<VS_FIXEDFILEINFO>())
    {
        return Err(invalid());
    }
    let fixed = unsafe { pointer.cast::<VS_FIXEDFILEINFO>().read_unaligned() };
    if fixed.dwSignature != 0xfeef04bd
        || fixed.dwFileVersionMS != fixed.dwProductVersionMS
        || fixed.dwFileVersionLS != fixed.dwProductVersionLS
    {
        return Err(invalid());
    }
    let found = unsafe {
        VerQueryValueW(
            data.as_ptr().cast(),
            w!("\\StringFileInfo\\041204b0\\ProductName"),
            &mut pointer,
            &mut length,
        )
    };
    let name: Vec<u16> = "Picagil\0".encode_utf16().collect();
    if !found.as_bool()
        || length as usize != name.len()
        || !in_buffer(&data, pointer, name.len() * size_of::<u16>())
    {
        return Err(invalid());
    }
    for (index, expected) in name.iter().enumerate() {
        if unsafe { pointer.cast::<u16>().add(index).read_unaligned() }
            != *expected
        {
            return Err(invalid());
        }
    }
    Ok([
        (fixed.dwFileVersionMS >> 16) as u16,
        fixed.dwFileVersionMS as u16,
        (fixed.dwFileVersionLS >> 16) as u16,
        fixed.dwFileVersionLS as u16,
    ])
}

fn in_buffer(data: &[u8], pointer: *mut c_void, size: usize) -> bool {
    let start = data.as_ptr() as usize;
    let pointer = pointer as usize;
    pointer >= start
        && pointer
            .checked_add(size)
            .is_some_and(|end| end <= start + data.len())
}

fn unique_sibling(current: &Path, extension: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let mut name = current.file_name().unwrap().to_os_string();
    name.push(format!(
        ".update-{}-{nanos}-{id}.{extension}",
        std::process::id()
    ));
    current.with_file_name(name)
}

struct StagedFile {
    path: PathBuf,
    writer: Option<File>,
    owned: bool,
}

impl StagedFile {
    fn create(current: &Path) -> Result<Self, String> {
        for _ in 0..16 {
            let path = unique_sibling(current, "tmp");
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .share_mode(0)
                .open(&path)
            {
                Ok(writer) => {
                    return Ok(Self {
                        path,
                        writer: Some(writer),
                        owned: true,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    continue;
                }
                Err(error) => {
                    return Err(trf!(
                        "업데이트 임시 파일을 만들지 못했습니다: {error}",
                        "Couldn't create a temporary update file: {error}",
                        "更新用の一時ファイルを作成できませんでした: {error}",
                        "无法创建更新临时文件：{error}"
                    ));
                }
            }
        }
        Err(tr!(
            "고유한 업데이트 임시 파일 이름을 확보하지 못했습니다.",
            "Couldn't find a unique name for the temporary update file.",
            "更新用一時ファイルの一意な名前を確保できませんでした。",
            "无法获得唯一的更新临时文件名。"
        )
        .into())
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        let writer = self.writer.as_mut().unwrap();
        writer
            .write_all(bytes)
            .and_then(|()| writer.sync_all())
            .map_err(|error| {
                trf!(
                    "업데이트 임시 파일을 저장하지 못했습니다: {error}",
                    "Couldn't save the temporary update file: {error}",
                    "更新用の一時ファイルを保存できませんでした: {error}",
                    "无法保存更新临时文件：{error}"
                )
            })?;
        self.writer.take();
        Ok(())
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        self.writer.take();
        if self.owned {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn move_no_replace(source: &Path, destination: &Path) -> io::Result<()> {
    let source = wide_path(source);
    let destination = wide_path(destination);
    unsafe { MoveFileW(PCWSTR(source.as_ptr()), PCWSTR(destination.as_ptr())) }
        .map_err(|error| io::Error::from_raw_os_error(error.code().0 & 0xffff))
}

fn replace_with_backup(
    current: &Path,
    staged: &Path,
    mut move_file: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> Result<PathBuf, String> {
    for _ in 0..16 {
        let backup = unique_sibling(current, "bak");
        match move_file(current, &backup) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                continue;
            }
            Err(error) => {
                return Err(trf!(
                    "기존 실행 파일을 백업하지 못했습니다: {error}",
                    "Couldn't back up the current program file: {error}",
                    "既存の実行ファイルをバックアップできませんでした: {error}",
                    "无法备份现有程序文件：{error}"
                ));
            }
        }
        if let Err(error) = move_file(staged, current) {
            return match move_file(&backup, current) {
                Ok(()) => Err(trf!(
                    "업데이트 파일 교체에 실패하여 기존 파일을 복원했습니다: {error}",
                    "Couldn't replace the program file, so the previous one was restored: {error}",
                    "ファイルの置き換えに失敗したため、元のファイルを復元しました: {error}",
                    "替换更新文件失败，已恢复原文件：{error}"
                )),
                Err(restore) => Err(
                    trf!("업데이트 파일 교체 실패: {error}. 기존 파일 복원 실패: {restore}. 복구용 백업: {}", "Couldn't replace the program file: {error}. Couldn't restore the previous file: {restore}. Recovery backup: {}", "ファイルの置き換えに失敗: {error}。元のファイルの復元に失敗: {restore}。復旧用バックアップ: {}", "替换更新文件失败：{error}。恢复原文件失败：{restore}。恢复用备份：{}";
                        backup.display()
                    ),
                ),
            };
        }
        return Ok(backup);
    }
    Err(tr!("기존 백업을 덮어쓰지 않는 파일 이름을 확보하지 못했습니다.", "Couldn't find a backup name that wouldn't overwrite an existing backup.", "既存のバックアップを上書きしないファイル名を確保できませんでした。", "无法获得不会覆盖现有备份的文件名。").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let path = unique_sibling(
                &std::env::temp_dir().join("picagil-update-test"),
                "dir",
            );
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn embedded_version_matches_package() {
        let path = std::env::current_exe().unwrap();
        let numbers =
            crate::update::version(env!("CARGO_PKG_VERSION")).unwrap();
        assert_eq!(
            file_version(&path).unwrap(),
            [numbers[0], numbers[1], numbers[2], 0]
        );
    }

    #[test]
    fn rejects_invalid_digest_and_non_x64_pe() {
        let digest = format!("{:x}", Sha256::digest(b"abc"));
        assert!(validate_digest(b"abc", &digest).is_ok());
        assert!(validate_digest(b"abcd", &digest).is_err());
        assert!(validate_digest(b"abc", &digest.to_uppercase()).is_err());
        assert!(validate_digest(b"abc", "").is_err());
        assert!(validate_pe(b"MZ").is_err());
        let mut pe = vec![0u8; 64 + 24 + 112];
        pe[..2].copy_from_slice(b"MZ");
        pe[0x3c..0x40].copy_from_slice(&64u32.to_le_bytes());
        pe[64..68].copy_from_slice(b"PE\0\0");
        pe[68..70].copy_from_slice(&0x8664u16.to_le_bytes());
        pe[84..86].copy_from_slice(&112u16.to_le_bytes());
        pe[86..88].copy_from_slice(&2u16.to_le_bytes());
        pe[88..90].copy_from_slice(&0x20bu16.to_le_bytes());
        assert!(validate_pe(&pe).is_ok());
        pe[68..70].copy_from_slice(&0x14cu16.to_le_bytes());
        assert!(validate_pe(&pe).is_err());
        pe[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(validate_pe(&pe).is_err());
    }

    #[test]
    fn restart_rejects_file_changed_after_installation() {
        let directory = TestDir::new();
        let path = directory.0.join("Picagil.exe");
        let expected = b"new";
        fs::write(&path, b"old").unwrap();
        let installed = InstalledUpdate {
            path,
            digest: format!("{:x}", Sha256::digest(expected)),
            size: expected.len(),
        };

        assert_eq!(
            installed.restart().unwrap_err(),
            "교체된 실행 파일이 변경되었습니다."
        );
    }

    #[test]
    fn replacement_preserves_backup_and_older_backups() {
        let directory = TestDir::new();
        let current = directory.0.join("Picagil.exe");
        let staged = directory.0.join("staged.tmp");
        let previous = directory.0.join("Picagil.exe.update-previous.bak");
        fs::write(&current, b"old").unwrap();
        fs::write(&staged, b"new").unwrap();
        fs::write(&previous, b"previous").unwrap();
        let backup =
            replace_with_backup(&current, &staged, move_no_replace).unwrap();
        assert_eq!(fs::read(&current).unwrap(), b"new");
        assert_eq!(fs::read(&backup).unwrap(), b"old");
        assert_eq!(fs::read(&previous).unwrap(), b"previous");
        assert!(!staged.exists());
    }

    #[test]
    fn replacement_failure_restores_original() {
        let directory = TestDir::new();
        let current = directory.0.join("Picagil.exe");
        let staged = directory.0.join("missing.tmp");
        fs::write(&current, b"old").unwrap();
        assert!(
            replace_with_backup(&current, &staged, move_no_replace).is_err()
        );
        assert_eq!(fs::read(&current).unwrap(), b"old");
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 1);
    }

    #[test]
    fn backup_name_collision_preserves_existing_file() {
        let directory = TestDir::new();
        let current = directory.0.join("Picagil.exe");
        let staged = directory.0.join("staged.tmp");
        fs::write(&current, b"old").unwrap();
        fs::write(&staged, b"new").unwrap();
        let mut collision = None;
        let backup =
            replace_with_backup(&current, &staged, |source, destination| {
                if collision.is_none() {
                    fs::write(destination, b"previous").unwrap();
                    collision = Some(destination.to_path_buf());
                }
                move_no_replace(source, destination)
            })
            .unwrap();
        assert_eq!(fs::read(collision.unwrap()).unwrap(), b"previous");
        assert_eq!(fs::read(backup).unwrap(), b"old");
        assert_eq!(fs::read(current).unwrap(), b"new");
    }

    #[test]
    fn rollback_failure_preserves_backup_and_conflicting_destination() {
        let directory = TestDir::new();
        let current = directory.0.join("Picagil.exe");
        let staged = directory.0.join("staged.tmp");
        fs::write(&current, b"old").unwrap();
        fs::write(&staged, b"new").unwrap();
        let mut backup = None;
        let error =
            replace_with_backup(&current, &staged, |source, destination| {
                if source == current {
                    backup = Some(destination.to_path_buf());
                } else if source == staged {
                    fs::write(destination, b"conflict").unwrap();
                }
                move_no_replace(source, destination)
            })
            .unwrap_err();
        assert!(error.contains("복원 실패"));
        assert_eq!(fs::read(backup.unwrap()).unwrap(), b"old");
        assert_eq!(fs::read(current).unwrap(), b"conflict");
        assert_eq!(fs::read(staged).unwrap(), b"new");
    }

    #[test]
    fn existing_destination_is_never_overwritten() {
        let directory = TestDir::new();
        let source = directory.0.join("source");
        let target = directory.0.join("target");
        fs::write(&source, b"source").unwrap();
        fs::write(&target, b"target").unwrap();
        assert!(move_no_replace(&source, &target).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"source");
        assert_eq!(fs::read(&target).unwrap(), b"target");
    }

    #[test]
    fn staged_cleanup_only_removes_owned_temporary_file() {
        let directory = TestDir::new();
        let current = directory.0.join("Picagil.exe");
        fs::write(&current, b"old").unwrap();
        let path;
        {
            let mut staged = StagedFile::create(&current).unwrap();
            staged.write(b"new").unwrap();
            path = staged.path.clone();
            let locked = read_locked(&path).unwrap();
            assert!(OpenOptions::new().write(true).open(&path).is_err());
            assert!(fs::remove_file(&path).is_err());
            drop(locked);
        }
        assert!(!path.exists());
        assert_eq!(fs::read(&current).unwrap(), b"old");
    }
}
