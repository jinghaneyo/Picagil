"""격리된 창 입력과 DIB 출력으로 확인하는 추가 캡처 시험."""

import math
import time

import win32con as wc
import win32gui as gui

from scenarios import case, box, changed, button, read
from windows_ui import children, require, wait


class SkipCase(Exception):
    pass


def settle(a):
    gui.SendMessageTimeout(a.h, wc.WM_NULL, 0, 0, 2, 2000)
    time.sleep(0.08)


def wheel(a, delta, x=100, y=60):
    a.mouse(wc.WM_MOUSEWHEEL, x, y, (delta & 0xFFFF) << 16)


def pan(a, dx=50, dy=50, cancel=False):
    a.mouse(wc.WM_RBUTTONDOWN, 300, 200, 2)
    a.mouse(wc.WM_MOUSEMOVE, 300 + dx, 200 + dy, 2)
    if cancel:
        a.key(27)
    a.mouse(wc.WM_RBUTTONUP, 300 + dx, 200 + dy)


def reset(a):
    a.menu(138, 24)


def copied(a, size=(301, 177), right=400, bottom=236):
    settle(a)
    if a.output.exists():
        a.output.unlink()
    a.drag(right - 35, bottom + 24, right - 35, bottom + 24)
    return a.image(size)


def zoom_probe(a, scale):
    a.key(ord('S'))
    a.drag(100, 60, 400, 236)
    image = copied(
        a, (math.floor(300 / scale) + 1, math.floor(176 / scale) + 1)
    )
    # 포인터 기준점에서 원본 (111,71)의 색 블록 위치도 확인한다.
    if image.width > 12 and image.height > 12:
        require(
            image.getpixel((11, 11)) == (22, 100, 216), '확대 기준점 원본 이동'
        )
    return image.size


def move_menu(a, x=500, y=50):
    a.drag(a.x + 60, a.y + 12, x + 60, y + 12)
    a.x, a.y = x, y


@case('DRAW-05', 'DRAW-06')
def colors_widths(a, key, folder):
    a.menu(40, 90)
    if key == 'DRAW-05':
        colors = [
            (244, 63, 70),
            (57, 134, 255),
            (36, 200, 121),
            (255, 206, 67),
            (0, 0, 0),
            (255, 255, 255),
        ]
        # 흰 선도 실제로 그려졌는지 확인할 수 있게 검은 상자를 먼저 둔다.
        a.menu(132, 258)
        a.menu(148, 315)
        a.drag(325, 100, 345, 170)
        a.menu(94, 315)
        for n in range(6):
            a.menu(24 + 27 * n, 258)
            a.drag(150 + 35 * n, 100, 170 + 35 * n, 170)
        a.select()
        im = a.finish()
        for n, color in enumerate(colors):
            require(
                im.getpixel((50 + 35 * n, 75)) == color, f'기본 색 {n} 불일치'
            )
        require(im.getpixel((222, 75)) == (0, 0, 0), '흰 선 배경 검정 선 누락')
        return '여섯 색의 선 내부 RGB와 기존 도형 색 유지 확인'
    a.menu(132, 258)
    for n, x in enumerate((150, 220, 290)):
        a.menu(40 + 54 * n, 315)
        a.drag(x, 100, x + 50, 160)
    a.select()
    im = a.finish()
    for x, width in zip((75, 145, 215), (2, 4, 8)):
        count = sum(im.getpixel((x, y)) == (0, 0, 0) for y in range(30, 50))
        require(count == width, f'원본 선 굵기 {width}px 불일치: {count}')
    return 'DIB 상단 선 내부의 검정 픽셀 수 2·4·8px 확인'


@case('DRAW-07', 'DRAW-08')
def custom_color(a, key, folder):
    a.menu(40, 90)
    if key == 'DRAW-07':
        a.drag(150, 100, 200, 170)
    else:
        a.menu(51, 258)
    a.menu(120, 232)
    h = a.dialog('')
    fields = children(h)
    # ChooseColor 공통 대화상자의 RGB 입력 식별자.
    if not all(i in fields for i in (706, 707, 708)):
        button(a, h, 2)
        raise SkipCase('색상 대화상자 RGB 입력 컨트롤을 찾을 수 없음')
    for i, value in zip((706, 707, 708), (18, 52, 86)):
        gui.SendMessage(fields[i], wc.WM_SETTEXT, 0, str(value))
    button(a, h, 1 if key == 'DRAW-07' else 2)
    wait(lambda: not gui.IsWindow(h), '색상 대화상자 종료 실패')
    a.drag(260, 100, 330, 170)
    a.select()
    im = a.finish()
    require(
        im.getpixel((160, 75))
        == ((18, 52, 86) if key == 'DRAW-07' else (57, 134, 255)),
        '직접 색 확정/취소 결과 불일치',
    )
    if key == 'DRAW-07':
        require(im.getpixel((50, 75)) == (244, 63, 70), '기존 도형 색 변경')
    return 'RGB 직접 입력의 확정/취소 및 DIB 직선 색 확인'


@case('DRAW-12', 'FLOW-02')
def history(a, key, folder):
    box(a)
    a.select()
    first = copied(a)
    a.menu(120, 90)
    a.drag(190, 120, 290, 170)
    a.menu(40, 360)
    if key == 'DRAW-12':
        a.select()
        wheel(a, 360)
        pan(a)
        reset(a)
        a.drag(200, 100, 300, 200, True)
    a.menu(120, 360)
    a.select()
    im = a.finish()
    require(
        first.size == im.size and first.tobytes() != im.tobytes(),
        '타원 복구 누락',
    )
    require(im.getpixel((50, 80)) == (244, 63, 70), '기존 사각형 소실')
    require(
        changed(im, (85, 55, 195, 115)) > changed(first, (85, 55, 195, 115)),
        '타원 픽셀 누락',
    )
    return '초안과 수정본 DIB 비교: 사각형 유지, 되돌린 타원 재실행 확인'


@case(
    'VIEW-01', 'VIEW-02', 'VIEW-04', 'VIEW-05', 'VIEW-09', 'VIEW-10', 'VIEW-11'
)
def views(a, key, folder):
    evidence = []
    if key == 'VIEW-01':
        for delta, scales in [
            (120, (1.25, 1.5, 2, 3, 4, 6, 8)),
            (-120, (6, 4, 3, 2, 1.5, 1.25, 1, 0.75, 0.5, 0.25)),
        ]:
            for scale in scales:
                wheel(a, delta)
                evidence.append(zoom_probe(a, scale))
    elif key == 'VIEW-02':
        wheel(a, 1200)
        for _ in range(4):
            wheel(a, 30)
        wheel(a, -120)
        evidence.append(zoom_probe(a, 6))
        wheel(a, -2400)
        for _ in range(4):
            wheel(a, -30)
        wheel(a, 120)
        evidence.append(zoom_probe(a, 0.5))
    elif key == 'VIEW-04':
        wheel(a, 90)
        wheel(a, 120, a.x + 5, a.y + 40)
        wheel(a, 30)
        wheel(a, 90)
        evidence.append(zoom_probe(a, 1.25))
    elif key == 'VIEW-05':
        wheel(a, -360)
        _, _, width, height = gui.GetClientRect(a.h)
        x, y = width - 20, height - 20
        wheel(a, 360, x, y)
        a.drag(x - 30, y - 30, x, y)
        a.menu(40, 90)
        a.drag(x - 30, y - 30, x, y)
        wheel(a, 120)
        evidence.append(zoom_probe(a, 0.5))
    elif key == 'VIEW-09':
        pan(a, 50, 0)
        evidence.append(zoom_probe(a, 1))
        wheel(a, -120)
        pan(a, 50, 0)
        evidence.append(zoom_probe(a, 0.75))
        reset(a)
        wheel(a, 360)
        pan(a, 50, 0)
        a.mouse(wc.WM_MOUSEMOVE, 450, 200)
        a.key(ord('S'))
        a.drag(150, 60, 750, 412)
        im = copied(a, right=750, bottom=412)
        require(changed(im) == 0, '팬 후 원본 위치 또는 도형 변경')
    elif key == 'VIEW-10':
        box(a)
        a.select()
        wheel(a, 360)
        a.mouse(wc.WM_RBUTTONDOWN, 300, 200, 2)
        a.mouse(wc.WM_MOUSEMOVE, 260, 160, 2)
        wheel(a, 120)
        a.key(13)
        a.key(27)
        a.mouse(wc.WM_RBUTTONUP, 260, 160)
        settle(a)
        require(not a.output.exists(), '팬 도중 복사 실행')
        a.key(ord('S'))
        a.drag(100, 60, 700, 412)
        im = copied(a, right=700, bottom=412)
        require(
            im.getpixel((50, 80)) == (244, 63, 70), '팬 취소 후 마킹 위치 변경'
        )
    else:
        wheel(a, 360)
        pan(a)
        a.menu(40, 90)
        a.drag(270, 190, 630, 310)
    reset(a)
    a.select()
    im = a.finish()
    if key == 'VIEW-11':
        require(
            im.getpixel((60, 70)) == (244, 63, 70), '팬 이후 원본 좌표 불일치'
        )
        require(im.getpixel((150, 70)) == (255, 255, 255), '사각형 내부 채움')
    return f'변환 중 DIB 크기 {evidence}, 원복 후 301×177 및 모서리 확인'


@case('COPY-04', 'COPY-05', 'COPY-06', 'COPY-07', 'COPY-08')
def clipboard_errors(a, key, folder):
    if key == 'COPY-04':
        a.menu(40, 147)
        a.drag(80, 140, 450, 140)
        a.select()
        move_menu(a, 180, 70)
        im = a.finish()
        require(
            im.getpixel((150, 80)) == (244, 63, 70), '선택 내부 화살표 누락'
        )
        require(
            im.getpixel((150, 110)) == (255, 255, 255), '메뉴가 출력에 포함됨'
        )
        return '선택 밖 화살표 자르기와 메뉴 아래 원본 복원 확인'
    box(a)
    a.select()
    signal = folder / ('deny' if key == 'COPY-07' else 'busy')
    signal.touch()
    attempts = folder / 'attempts'
    a.key(13)
    if key == 'COPY-05':
        for _ in range(9):
            a.key(13)
        wait(
            lambda: attempts.exists() and attempts.stat().st_size >= 3,
            'Busy 3회 관측 실패',
        )
        signal.unlink()
        a.exit()
        require(
            attempts.stat().st_size == 4, '중복 게시 시도 또는 Busy 횟수 불일치'
        )
        im = a.image()
    elif key == 'COPY-08':
        # Enter와 Esc를 같은 송신 루프에서 보내 첫 60ms 타이머 전에 취소한다.
        a.key(27)
        settle(a)
        signal.unlink()
        before = attempts.stat().st_size if attempts.exists() else 0
        time.sleep(1)
        require(
            not a.output.exists() and gui.IsWindow(a.h),
            '취소 후 자동 복사/종료',
        )
        require(attempts.stat().st_size == before == 1, '취소 후 재시도 지속')
        im = a.finish()
    else:
        wait(
            lambda: (
                attempts.exists()
                and attempts.stat().st_size >= (1 if key == 'COPY-07' else 7)
            ),
            '오류 주입 게시 시도 없음',
        )
        settle(a)
        require(
            gui.IsWindow(a.h) and not a.output.exists(),
            '실패를 성공 종료로 처리',
        )
        signal.unlink()
        im = a.finish()
    require(im.getpixel((50, 80)) == (244, 63, 70), '재시도 후 마킹 소실')
    return f'격리 게시 어댑터 {attempts.stat().st_size}회, 선택·마킹 유지; 실제 OS 클립보드는 미검증'


@case('BAR-02', 'BAR-05', 'BAR-07', 'BOOT-05', 'BOOT-06')
def toolbar_start(a, key, folder):
    if key == 'BOOT-06':
        wheel(a, 120)
        zoom_probe(a, 1.25)
        reset(a)
        a.select()
        a.finish()
        return '시작 직후 휠 입력, 125% 원본 크기와 원복 DIB 확인; 안내 표시 시점은 미계측'
    box(a)
    if key == 'BOOT-05':
        a.select()
        im = a.finish()
        require(changed(im) > 100, '시작 직후 사각형 누락')
        raise SkipCase(
            '메뉴 선입력만 확인: Shift+R의 시작 안내 중 입력 시점·수정키 전송 환경 없음'
        )
    a.select()
    old_x, old_y = a.x, a.y
    move_menu(a, 500, 50)
    if key == 'BAR-05':
        a.key(9)
        a.key(9)
        wheel(a, 360)
        pan(a)
        reset(a)
        # 이동한 메뉴의 사각형 버튼으로 새 도형을 그려 클릭 판정을 확인한다.
        a.menu(40, 90)
        a.drag(220, 120, 290, 170)
        a.select()
        im = a.finish()
        require(
            im.getpixel((120, 80)) == (244, 63, 70),
            '이동한 메뉴 클릭 위치 변경',
        )
    elif key == 'BAR-02':
        a.menu(40, 147)
        x, y = old_x + 20, old_y + 95
        a.drag(x, y, x + 90, y + 40)
        a.key(ord('S'))
        a.drag(x - 5, y - 5, x + 95, y + 45)
        im = a.finish((101, 51))
        require(changed(im, (0, 0, 101, 51)) > 50, '원래 메뉴 자리 화살표 누락')
    else:
        a.menu(120, 147)
        _, _, width, _ = gui.GetClientRect(a.h)
        x = width // 2
        a.mouse(wc.WM_MOUSEMOVE, x, 10)
        time.sleep(3)
        a.drag(x - 80, 10, x + 80, 10)
        move_menu(a, 500, 200)
        a.drag(x - 80, 30, x + 80, 30)
        a.key(ord('S'))
        a.drag(x - 90, 5, x + 90, 40)
        im = a.finish((181, 36))
        for y in (5, 25):
            require(
                im.getpixel((90, y)) == (244, 63, 70), '상단 중앙 자유선 누락'
            )
    return '실제 창 메뉴 이동/입력과 출력 도형 픽셀 확인'


def enter_text(a, bounds, value, resize=None):
    a.menu(60, 200)
    a.drag(*bounds)
    h = wait(lambda: gui.FindWindowEx(a.h, 0, 'Edit', None), '글상자 없음')
    settle(a)
    for char in value:
        a.send(h, wc.WM_CHAR, ord(char))
    wait(lambda: read(h, wc.WM_GETTEXTLENGTH) == len(value), '글자 입력 누락')
    if resize:
        a.drag(bounds[2], bounds[3], *resize)
        settle(a)
    a.send(h, wc.WM_KEYDOWN, 13)
    wait(lambda: not gui.IsWindow(h), '글자 확정 실패')
    a.key(ord('S'))


@case('FLOW-04')
def live_history(a, key, folder):
    box(a)
    enter_text(a, (170, 120, 300, 165), '초안 A')
    a.select()
    first = copied(a)
    a.menu(40, 500)
    h = a.dialog('실화면')
    button(a, h, 2)
    wait(lambda: not gui.IsWindow(h), '실화면 복귀 실패')
    a.overlay()
    restored = copied(a)
    require(first.tobytes() == restored.tobytes(), '실화면 복귀 후 초안 변경')
    a.menu(40, 360)
    a.menu(120, 360)
    require(copied(a).tobytes() == first.tobytes(), '복귀 후 이력 복원 실패')
    a.menu(40, 500)
    button(a, a.dialog('실화면'), 1)
    a.overlay()
    a.menu(40, 360)
    a.select()
    im = a.finish()
    require(im.getpixel((100, 90)) == (1, 255, 255), '새 캡처 식별 픽셀 없음')
    require(
        im.getpixel((50, 80)) == (255, 255, 255), '새 캡처 후 이전 도형 복구'
    )
    require(
        changed(im, (65, 55, 200, 105)) == 100, '새 캡처 후 이전 글자/도형 잔존'
    )
    return '실화면 복귀 DIB 동일, 이력 복구 동일, 새 캡처 식별 R=1·옛 글/도형 제거 확인'


@case('FLOW-03')
def zoomed_text(a, key, folder):
    # 격자의 파란 표식을 한 번 가렸다가 반대쪽으로 이동한다.
    move_menu(a, 100, 50)
    move_menu(a, 500, 50)
    wheel(a, 360)
    pan(a)
    enter_text(a, (170, 170, 450, 230), '확대 주석', resize=(490, 270))
    reset(a)
    a.select()
    im = a.finish()
    require(
        im.getpixel((11, 11)) == (22, 100, 216), '확대 주석 후 표식 위치 변경'
    )
    count = changed(im, (0, 25, 180, 120))
    require(count > 30, '확대·팬 후 주석 출력 누락')
    require(
        changed(im, (0, 125, 270, 145)) == 0,
        '글상자 밖 조절점 또는 편집 UI 잔존',
    )
    return f'가려진 합성 표식 이동·200% 팬·글상자 크기 조절 후 원본 주석 {count}픽셀 확인'
