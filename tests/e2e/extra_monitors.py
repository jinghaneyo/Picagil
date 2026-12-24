"""합성 모니터 배치에서 실제 오버레이 창과 DIB를 관찰한다."""

import win32con as wc
import win32event as event
import win32gui as gui
import win32process as wp

from windows_ui import children, wait, require
from scenarios import button


def windows(a):
    found = {}

    def collect(h, _):
        if (
            wp.GetWindowThreadProcessId(h)[1] == a.pid
            and gui.IsWindowVisible(h)
            and gui.GetClassName(h) == 'PicagilOverlay'
        ):
            found[gui.GetWindowRect(h)[:2]] = h

    gui.EnumWindows(collect, None)
    return found if len(found) == 2 else None


def menu(a, left):
    a.scale = 1.5 if left else 1
    a.x, a.y = (980, 70) if left else (1720, 245)


def settings(a):
    a.menu(125, 540)
    h = a.dialog('단축키')
    button(a, h, 2)
    wait(lambda: not gui.IsWindow(h), '설정 닫기 실패')


def monitor(desktop, exe, key, folder):
    marker = folder / 'layout'
    if key == 'BOOT-11':
        marker.write_text('error')
        with desktop.launch(exe, folder) as a:
            h = a.dialog('Picagil')
            wait(
                lambda: any(
                    '보조 모니터 읽기 실패' in gui.GetWindowText(c)
                    for c in children(h).values()
                ),
                '캡처 실패 안내 없음',
            )
            require(not a.find('PicagilOverlay'), '불완전한 편집기 노출')
            a.send(h, wc.WM_CLOSE)
            require(
                event.WaitForSingleObject(a.proc, 6000) == 0
                and wp.GetExitCodeProcess(a.proc) == 1,
                '오류 종료 실패',
            )
    layouts = {
        'MON-01': ['left', 'right'],
        'MON-04': ['left', 'right'],
        'MON-05': ['above'],
        'MON-06': ['gap'],
        'MON-07': ['gap'],
    }.get(key, ['left'])
    for layout in layouts:
        marker.write_text(layout)
        with desktop.launch(exe, folder) as a:
            a.overlay()
            handles = wait(lambda: windows(a), '두 번째 오버레이 누락')
            left = layout == 'left'
            a.h = handles[(-1280, 0) if left else (0, 0)]
            menu(a, left)
            if key == 'MON-01':
                settings(a)
                a.menu(145, 500)
                a.exit()
            elif key == 'MON-03':
                a.drag(1115, 91, 1800, 200, True)
                settings(a)
                a.drag(1115, 91, 1800, 200)
                a.h = handles[(0, 0)]
                a.x, a.y, a.scale = 430, 186, 1
                settings(a)
            elif key == 'MON-04':
                x = 1280 if left else 0
                a.drag(x - 160, 240, x + 239, 479)
                a.send(a.h, wc.WM_SYSKEYDOWN, wc.VK_F4, 1 << 29)
                a.exit()
                require(
                    not a.output.exists()
                    and not any(map(gui.IsWindow, handles.values())),
                    '종료 후 편집 창 또는 복사 결과 잔존',
                )
            elif key == 'MON-05':
                a.h = handles[(0, -800)]
                a.drag(0, 0, 1279, 799)
                image = a.finish((1280, 800))
                require(
                    image.getpixel((1279, 799)) == (160,) * 3,
                    '마지막 픽셀 손실',
                )
            elif key == 'MON-06':
                for _ in range(6):
                    a.mouse(wc.WM_MOUSEWHEEL, 300, 400, (-120 & 65535) << 16)
                a.drag(100, 330, 110, 335)
                a.key(13)
                a.menu(140, 25)
                a.drag(-100, 350, 100, 450)
                image = a.finish((201, 101))
                require(
                    image.getpixel((99, 5)) == (160,) * 3
                    and image.getpixel((100, 5)) == (255,) * 3,
                    '빈 영역 처리 후 경계 불일치',
                )
            elif key == 'MON-07':
                a.menu(40, 90)
                a.drag(150, 100, 330, 190)
                a.mouse(wc.WM_MOUSEWHEEL, 200, 100, 120 << 16)
                a.menu(130, 455)
                a.exit()
                image = a.image((3200, 1100))
                require(
                    image.getpixel((0, 0)) == (0,) * 3
                    and image.getpixel((0, 1099)) == (160,) * 3
                    and image.getpixel((3199, 0)) == (255,) * 3,
                    '전체 화면 배치 불일치',
                )
                require(
                    image.getpixel((1480, 100)) == (244, 63, 70),
                    '원본 위치의 마킹 손실',
                )
            else:
                if key == 'MON-02':
                    a.menu(45, 145)
                    a.key(9)
                    a.drag(1440, 400, 1200, 300)
                    a.key(ord('S'))
                else:
                    a.key(9)
                a.drag(1120, 240, 1519, 479)
                image = a.finish((400, 240))
                require(
                    image.getpixel((159, 5)) == (160,) * 3
                    and image.getpixel((160, 5)) == (255,) * 3,
                    '음수 좌표 경계 불일치',
                )
                if key == 'MON-02':
                    for region in [(0, 0, 160, 240), (160, 0, 400, 240)]:
                        require(
                            len(image.crop(region).getcolors(10000)) > 1,
                            '양쪽 화살표 누락',
                        )
    return {
        'MON-01': '두 시작 위치의 예상 메뉴에서 설정 및 닫기',
        'MON-02': '400×240 양쪽 화살표와 경계 159/160 확인',
        'MON-03': '150%에서 이동 취소 후 복원, 100%에서 이동 후 설정 열림',
        'MON-04': '두 시작 위치에서 모든 창 종료, 복사 없음',
        'MON-05': '음수 Y 보조 화면 1280×800 마지막 픽셀 확인',
        'MON-06': '비직사각형 빈 영역 선택 차단 후 201×101 경계 확인',
        'MON-07': '선택 없이 3200×1100 복사 후 종료, 두 모니터·빈 공간·마킹 확인',
        'BOOT-11': '단일 장치 읽기 실패 시 전체 중단, 재실행 후 양쪽 이미지 복원',
        'BOOT-08': '150% 시험 화면에서 시작하여 400×240 경계 복사',
    }[key]


CASES = {
    k: monitor
    for k in [
        'BOOT-08',
        'BOOT-11',
        'MON-01',
        'MON-02',
        'MON-03',
        'MON-04',
        'MON-05',
        'MON-06',
        'MON-07',
    ]
}
