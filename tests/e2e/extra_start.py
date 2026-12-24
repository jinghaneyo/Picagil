"""합성 화면 고정 및 격리된 실행 폴더 쓰기 제한 시험."""

import shutil
import time

import win32con as wc
import win32security as security
import ntsecuritycon as nt
import win32api

from scenarios import box, button, changed
from windows_ui import wait, require
import win32gui as gui


def start(desktop, exe, key, folder):
    if key == 'BOOT-01':
        (folder / 'frame-id').touch()
        with desktop.launch(exe, folder) as a:
            a.overlay()
            time.sleep(3)
            a.drag(100, 60, 400, 236)
            a.drag(365, 260, 365, 260)
            initial = a.image()
            a.output.unlink()
            a.menu(40, 500)
            panel = a.dialog('실화면')
            button(a, panel, 1)
            wait(lambda: not gui.IsWindow(panel), '실화면에서 복귀 실패')
            a.overlay()
            a.select()
            new = a.finish()
            require(
                initial.getpixel((100, 90)) == (255, 255, 255)
                and new.getpixel((100, 90)) == (1, 255, 255),
                '초기 및 재캡처 표식 불일치',
            )
        return '3초 뒤 기본 영역 복사에서 첫 표식 유지, 순간캡처 후 식별값 변경. 실제 시계 제외'

    # 새로 만든 하위 디렉터리 자체에만 파일 추가를 금지하고 부모·자식은 변경하지 않는다.
    directory = folder / '읽기 전용 실행 경로'
    directory.mkdir()
    binary = directory / 'Picagil.exe'
    shutil.copyfile(exe, binary)
    dacl = security.DACL_SECURITY_INFORMATION
    user, _ = security.GetTokenInformation(
        security.OpenProcessToken(win32api.GetCurrentProcess(), wc.TOKEN_QUERY),
        security.TokenUser,
    )
    original = security.GetNamedSecurityInfo(
        str(directory), security.SE_FILE_OBJECT, dacl
    )
    old = original.GetSecurityDescriptorDacl()
    restricted = security.ACL()
    restricted.AddAccessDeniedAce(security.ACL_REVISION, nt.FILE_ADD_FILE, user)
    restricted.AddAccessAllowedAce(
        security.ACL_REVISION,
        nt.FILE_GENERIC_READ | nt.FILE_GENERIC_EXECUTE | nt.WRITE_DAC,
        user,
    )
    try:
        security.SetNamedSecurityInfo(
            str(directory),
            security.SE_FILE_OBJECT,
            dacl | security.UNPROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            restricted,
            None,
        )
        try:
            (directory / 'probe').touch()
        except PermissionError:
            pass
        else:
            raise AssertionError('격리 실행 경로 쓰기 제한 미적용')
        with desktop.launch(binary, folder) as a:
            a.overlay()
            box(a)
            a.select()
            require(changed(a.finish()) > 100, '읽기 전용 경로의 마킹 누락')
        require(list(directory.iterdir()) == [binary], '실행 폴더에 파일 생성')
    finally:
        security.SetNamedSecurityInfo(
            str(directory),
            security.SE_FILE_OBJECT,
            dacl | security.UNPROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            old,
            None,
        )
    return '한글·공백 경로의 파일 추가 거부 확인, DIB 마킹 복사 후 실행 폴더에는 exe만 유지'


CASES = {'BOOT-01': start, 'BOOT-09': start}
