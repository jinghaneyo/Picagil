"""사용자 프로필이 아닌 격리 사본의 단축키 파일과 창 동작을 연결한다."""

import win32con as wc
import win32file
import win32gui as gui
from extra_update import setting
from scenarios import box, button, changed, read, text_pixels
from windows_ui import children, wait, require

BASE = """region=Ctrl+R
rectangle=Shift+R
text=Shift+T
ellipse=Shift+E
arrow=F5
freehand=None
copy=None
copy_and_exit=None
"""


def locked(path, share):
    return win32file.CreateFile(
        str(path),
        wc.GENERIC_READ,
        share,
        None,
        wc.OPEN_EXISTING,
        wc.FILE_ATTRIBUTE_NORMAL,
        None,
    )


def arrow(a, code):
    a.key(code)
    a.drag(150, 100, 330, 190)
    a.select()
    require(changed(a.finish()) > 100, '화살표 출력 누락')


def check(desktop, exe, key, folder):
    path = folder / 'shortcuts.ini'
    path.write_text(BASE, encoding='utf8')
    if key == 'KEY-10':
        for value in [
            BASE.split('\n', 1)[1],
            BASE + 'region=F2\n',
            BASE + 'unknown=F9\n',
            BASE.replace('F5', 'Ctrl+Ctrl+A'),
            BASE.replace('F5', 'F13'),
            BASE.replace('F5', 'S'),
            BASE.replace('arrow=', 'arrow '),
        ]:
            path.write_text(value, encoding='utf8')
            with desktop.launch(exe, folder) as a:
                a.overlay()
                require(
                    setting(a, 4) == 0, '잘못된 단축키 파일에서 일부만 적용됨'
                )
                require(
                    path.read_text(encoding='utf8') == value,
                    '오류 설정 덮어쓰기',
                )
        return '설정 오류 7종에서 전체 기본값 복귀, 입력 파일 보존'
    if key == 'KEY-11':
        raw = '\ufeff# test\n\n ; memo\n' + BASE.replace(
            'region=Ctrl+R', 'region = ctrl + r'
        ).replace('F5', 'f9').replace('freehand=None', 'freehand=nOnE')
        path.write_text(raw, encoding='utf8')
        with desktop.launch(exe, folder) as a:
            a.overlay()
            require(setting(a, 4) == 120, 'F9 읽기 실패')
            arrow(a, 120)
        return 'BOM·주석·공백·혼합 대소문자 설정에서 F9 화살표 출력'
    if key == 'KEY-12':
        handle = locked(path, 0)
        try:
            with desktop.launch(exe, folder) as a:
                a.overlay()
                require(setting(a, 4) == 0, '잠금 시 기본값 복귀 실패')
        finally:
            handle.Close()
        with desktop.launch(exe, folder) as a:
            a.overlay()
            require(setting(a, 4) == 116, '잠금 해제 후 F5 복원 실패')
            arrow(a, 116)
        return '읽기 잠금 시 기본값, 잠금 해제 후 재실행 F5 화살표 출력'
    if key == 'KEY-13':
        before = path.read_bytes()
        with desktop.launch(exe, folder) as a:
            a.overlay()
            box(a)
            handle = locked(path, wc.FILE_SHARE_READ)
            try:
                a.menu(120, 540)
                h = a.dialog('단축키')
                read(children(h)[1104], 0x401, 120)
                button(a, h, 1)

                def alert():
                    msg = a.find('#32770', '단축키')
                    return msg if msg and msg != h else None

                msg = wait(alert, '저장 오류 창 누락')
                a.send(msg, wc.WM_CLOSE)
                wait(lambda: not gui.IsWindow(msg), '저장 오류 창 닫기 실패')
                button(a, h, 2)
                wait(lambda: not gui.IsWindow(h), '저장 취소 실패')
                require(
                    path.read_bytes() == before and setting(a, 4) == 116,
                    '실패 후 F5 소실',
                )
            finally:
                handle.Close()
            setting(a, 4, 120)
            require(not list(folder.glob('*.tmp')), '임시 설정 잔존')
        with desktop.launch(exe, folder) as a:
            a.overlay()
            require(setting(a, 4) == 120, '저장 재시도 후 F9 소실')
            arrow(a, 120)
        return '교체 잠금 오류 시 기존 바이트와 F5 보존, 해제 후 F9 저장·재실행'
    config = (
        BASE.replace('Ctrl+R', 'F1')
        .replace('Shift+R', 'F2')
        .replace('Shift+T', 'F3')
    )
    config = config.replace('freehand=None', 'freehand=A').replace(
        'arrow=F5', 'arrow=Ctrl+Alt+A'
    )
    path.write_text(config, encoding='utf8')
    with desktop.launch(exe, folder) as a:
        a.overlay()
        if key == 'KEY-14':
            a.key(113)
            a.mouse(wc.WM_LBUTTONDOWN, 150, 100, 1)
            a.key(114)
            a.mouse(wc.WM_MOUSEMOVE, 330, 190, 1)
            a.mouse(wc.WM_LBUTTONUP, 330, 190)
            a.key(112)
            a.drag(100, 60, 400, 236)
            require(
                a.finish().getpixel((50, 80)) == (244, 63, 70),
                '드래그 도중 도구 변경',
            )
            return 'F2 드래그 중 F3 입력에도 사각형 유지, F1 영역 선택'
        a.key(114)
        a.drag(145, 100, 335, 185)
        h = wait(
            lambda: gui.FindWindowEx(a.h, 0, 'Edit', None), 'F3 편집 시작 실패'
        )
        value = 'AQA' if key == 'KEY-08' else '진행 중Z'
        for char in value:
            a.send(h, wc.WM_CHAR, ord(char))
        wait(lambda: read(h, wc.WM_GETTEXTLENGTH) == len(value), '글자 소실')
        a.key(112)
        wait(lambda: not gui.IsWindow(h), '편집 중 F1 확정 실패')
        a.drag(100, 60, 400, 236)
        text_pixels(a.finish())
        return '입력기 문자열 길이 및 사용자 F1 전환 후 선택 출력, 시스템 조합 키·클립보드 제외'


CASES = {f'KEY-{i:02}': check for i in range(8, 15)}
