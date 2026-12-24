"""추가 글상자 시험. 실제 클립보드와 IME 상태는 변경하지 않는다."""

import ctypes
import time
import win32con as wc
import win32gui as gui
from windows_ui import require, wait
from scenarios import case, read


def edit(a):
    return wait(lambda: gui.FindWindowEx(a.h, 0, 'Edit', None), '편집 창 없음')


def value(h):
    length = read(h, wc.WM_GETTEXTLENGTH)
    buffer = ctypes.create_unicode_buffer(length + 1)
    ctypes.windll.user32.SendMessageW(
        ctypes.c_void_p(h), wc.WM_GETTEXT, length + 1, buffer
    )
    return buffer.value


def write(a, h, text):
    before = value(h)
    selected = read(h, wc.EM_GETSEL)
    start, end = selected & 65535, selected >> 16
    expected = before[:start] + text.replace('\n', '\r\n') + before[end:]
    if '\n' in text:
        gui.SendMessage(h, wc.EM_REPLACESEL, 1, text.replace('\n', '\r\n'))
    else:
        for char in text:
            a.send(h, wc.WM_CHAR, ord(char))
    wait(lambda: value(h) == expected, '입력 문자열 불일치')
    time.sleep(0.06)


def choose(a, h, start=0, end=-1):
    gui.SendMessage(h, wc.EM_SETSEL, start, end)


def close_edit(a, h, cancel=False):
    a.send(h, wc.WM_KEYDOWN, 27 if cancel else 13)
    wait(lambda: not gui.IsWindow(h), '편집 종료 실패')


def create(a, text='X', bounds=(500, 300, 740, 420)):
    toolbar(a, 60, 200, getattr(a, '_extra_text_mode', False))
    a._extra_text_mode = True
    a.drag(*bounds)
    h = edit(a)
    write(a, h, text)
    close_edit(a, h)
    return reopen(a, bounds[0] + 30, bounds[1] + 30)


def reopen(a, x=530, y=330):
    toolbar(a, 60, 200, getattr(a, '_extra_text_mode', False))
    a._extra_text_mode = True
    a.drag(x, y, x, y)
    return edit(a)


def toolbar(a, x, y, text=True):
    # 글자 도구에서는 막대 높이가 128 논리 픽셀 늘어난다.
    _, _, width, height = gui.GetClientRect(a.h)
    total = 718 if text else 590
    scale = min(a.scale, height / (total + 24))
    left = round(width - 200 * scale)
    top = round((height - total * scale) / 2)
    px, py = left + round(x * scale), top + round((y + 28) * scale)
    a.drag(px, py, px, py)
    time.sleep(0.08)


def snapshot(a, bounds=(450, 250, 950, 500)):
    require(not gui.FindWindowEx(a.h, 0, 'Edit', None), '확정 전 이미지 조회')
    was_text = getattr(a, '_extra_text_mode', True)
    a.key(ord('S'))
    a._extra_text_mode = False
    a.drag(*bounds)
    if a.output.exists():
        a.output.unlink()
    right, bottom = bounds[2], bounds[3]
    a.drag(right - 35, bottom + 24, right - 35, bottom + 24)
    im = a.image((bounds[2] - bounds[0] + 1, bounds[3] - bounds[1] + 1))
    a.key(27)
    a._extra_text_mode = was_text
    return im


def ink(im):
    points = [
        (x, y)
        for y in range(im.height)
        for x in range(im.width)
        if im.getpixel((x, y)) == (244, 63, 70)
    ]
    require(points, '빨간 글자 출력 누락')
    return min(x for x, y in points), min(y for x, y in points)


@case('TXT-04')
def partial_edit(a, key, folder):
    h = create(a, 'ABCDE')
    close_edit(a, h)
    h = create(a, '두 번째', (800, 300, 1000, 420))
    close_edit(a, h)
    a.key(ord('S'))
    a._extra_text_mode = False
    a.menu(40, 90)
    a.drag(600, 460, 700, 490)
    h = reopen(a)
    choose(a, h, 1, 3)
    write(a, h, 'xy')
    require(value(h) == 'AxyDE', '부분 치환 실패')
    close_edit(a, h, True)
    h = reopen(a)
    require(value(h) == 'ABCDE', '취소한 내용이 저장됨')
    choose(a, h, 1, 3)
    write(a, h, 'xy')
    close_edit(a, h)
    h = reopen(a)
    require(value(h) == 'AxyDE', '확정한 내용 소실')
    close_edit(a, h)
    h = reopen(a, 830, 330)
    require(value(h) == '두 번째', '다른 상자 내용 변경')
    close_edit(a, h)
    im = snapshot(a, (450, 250, 1050, 520))
    require(im.getpixel((150, 225)) == (244, 63, 70), '다른 사각형 소실')
    return '부분 선택 API로 치환·Esc 복원·재편집 문자열 및 다른 상자·사각형 픽셀 확인; 마우스 문자 선택·순서 미확인'


@case('TXT-05')
def overlapping(a, key, folder):
    h = create(a, '먼저')
    close_edit(a, h)
    h = create(a, '나중', (460, 260, 700, 380))
    close_edit(a, h)
    h = reopen(a, 600, 340)
    require(
        value(h) == '나중', '겹침에서 마지막 상자 선택 실패: ' + repr(value(h))
    )
    choose(a, h)
    write(a, h, '나중 수정')
    close_edit(a, h)
    h = reopen(a, 720, 400)
    require(value(h) == '먼저', '앞 상자 내용 훼손')
    close_edit(a, h)
    h = reopen(a, 600, 340)
    require(value(h) == '나중 수정', '겹친 상자 수정 소실')
    close_edit(a, h)
    return '겹침 내부 마지막 상자 선택·수정과 기존 상자 문자열 보존 확인; 개별 서식 미확인'


@case(
    'BOX-01',
    'BOX-02',
    'BOX-03',
    'BOX-04',
    'BOX-05',
    'BOX-06',
    'BOX-07',
    'BOX-08',
)
def resize(a, key, folder):
    specs = {
        'BOX-01': ((500, 300, 520, 310), (20, 10)),
        'BOX-02': ((620, 300, 640, 310), (0, 10)),
        'BOX-03': ((740, 300, 760, 310), (0, 10)),
        'BOX-04': ((500, 360, 520, 370), (20, 0)),
        'BOX-05': ((740, 360, 760, 370), (0, 0)),
        'BOX-06': ((500, 420, 520, 430), (20, 0)),
        'BOX-07': ((620, 420, 640, 430), (0, 0)),
        'BOX-08': ((740, 420, 760, 430), (0, 0)),
    }
    h = create(a)
    close_edit(a, h)
    before = ink(snapshot(a))
    h = reopen(a)
    drag, expected = specs[key]
    a.drag(*drag)
    close_edit(a, h)
    after = ink(snapshot(a))
    require(
        (after[0] - before[0], after[1] - before[1]) == expected,
        '조절 후 글자 원점 이동 불일치',
    )
    h = reopen(a, 550, 350)
    require(value(h) == 'X', '조절 후 내용 소실: ' + repr(value(h)))
    close_edit(a, h)
    return f'조절점 실제 드래그·확정 후 글자 원점 변화 {expected} 및 재편집 X 확인; 오른쪽·아래 테두리 좌표 미관측'


@case('BOX-09')
def moving(a, key, folder):
    h = create(a)
    close_edit(a, h)
    before = ink(snapshot(a))
    h = reopen(a)
    a.drag(550, 300, 590, 330)
    a.mouse(wc.WM_LBUTTONDOWN, 590, 330, 1)
    a.mouse(wc.WM_MOUSEMOVE, 650, 360, 1)
    a.key(27)
    time.sleep(0.15)
    a.mouse(wc.WM_LBUTTONUP, 650, 360)
    time.sleep(0.08)
    write(a, h, 'Y')
    require(value(h) in ('XY', 'YX'), '이동 취소 후 편집 불가')
    close_edit(a, h)
    after = ink(snapshot(a))
    require(
        after[0] - before[0] == 40 and after[1] - before[1] == 30,
        '이동 또는 취소 좌표 오류',
    )
    return '테두리 이동 40×30px와 두 번째 이동 Esc 취소·입력 지속 확인; 최종 상자 폭·높이 미관측'


@case('FMT-04')
def formatting(a, key, folder):
    h = create(a, 'ABC 한글')
    for x in (38, 92, 146):
        toolbar(a, x, 392)
    require(value(h) == 'ABC 한글', '서식 버튼이 본문 변경')
    close_edit(a, h)
    styled = snapshot(a)
    h = reopen(a)
    for x in (38, 92, 146):
        toolbar(a, x, 392)
    close_edit(a, h)
    plain = snapshot(a)
    require(styled.tobytes() != plain.tobytes(), 'B/I/U 렌더링 변화 없음')
    h = reopen(a)
    toolbar(a, 38, 392)
    toolbar(a, 146, 392)
    close_edit(a, h)
    final = snapshot(a)
    require(final.tobytes() != plain.tobytes(), '굵게·밑줄 재적용 누락')
    h = reopen(a)
    require(value(h) == 'ABC 한글', '재편집 본문 변경')
    close_edit(a, h)
    require(snapshot(a).tobytes() == final.tobytes(), '재편집 서식 소실')
    return 'B/I/U 버튼·해제·굵게/밑줄 재적용 및 재편집 출력 픽셀 확인; Ctrl+B/I/U 물리 키 미확인'


@case('FMT-05')
def alignment(a, key, folder):
    h = create(a, '짧은 줄\n긴 두 번째 줄', (500, 300, 800, 440))
    close_edit(a, h)
    left = snapshot(a)
    h = reopen(a)
    toolbar(a, 92, 430)
    close_edit(a, h)
    center = snapshot(a)
    h = reopen(a)
    toolbar(a, 146, 430)
    close_edit(a, h)
    right = snapshot(a)
    require(
        ink(left)[0] < ink(center)[0] < ink(right)[0],
        '세 정렬 글자 위치 불일치',
    )
    h = reopen(a)
    require(
        value(h).replace('\r', '') == '짧은 줄\n긴 두 번째 줄',
        '정렬 후 본문 변경',
    )
    close_edit(a, h)
    require(snapshot(a).tobytes() == right.tobytes(), '재편집 오른쪽 정렬 소실')
    return '두 줄 정렬 버튼의 출력 위치 및 재편집 오른쪽 정렬 픽셀 보존 확인; Ctrl+Enter 입력은 대체'


@case('HIST-01', 'HIST-05')
def draft_history(a, key, folder):
    h = create(a, 'A')
    choose(a, h, 1, 1)
    write(a, h, 'B')
    toolbar(a, 38, 392)
    if key == 'HIST-01':
        a.drag(740, 360, 760, 360)
        toolbar(a, 40, 488)
    toolbar(a, 40, 488)
    if key == 'HIST-05':
        choose(a, h, 2, 2)
        write(a, h, 'C')
        toolbar(a, 120, 488)
        require(value(h) == 'ABC', '분기 후 문자열 불일치')
    else:
        toolbar(a, 40, 488)
        require(value(h) == 'A', '초안 입력 이력 복원 실패')
        for _ in range(3):
            toolbar(a, 120, 488)
        require(value(h) == 'AB', '초안 다시 실행 실패')
    close_edit(a, h)
    require(ink(snapshot(a)), '이력 편집 렌더링 누락')
    return (
        '초안 이력 버튼으로 입력·서식·폭 순서 및 문자열 복원 확인; Ctrl 조합 키·서식 상태 개별 판정 미확인'
        if key == 'HIST-01'
        else '새 입력 분기 후 다시 실행 버튼으로 ABC 보존; 굵게 상태 개별 판정 미확인'
    )


def committed_setup(a):
    h = create(a, 'A')
    close_edit(a, h)
    h = create(a, 'B', (800, 300, 1000, 420))
    close_edit(a, h)
    return snapshot(a, (450, 250, 1050, 520))


@case('HIST-03')
def committed_revision(a, key, folder):
    before = committed_setup(a)
    h = reopen(a)
    choose(a, h)
    write(a, h, '수정')
    toolbar(a, 50, 258)
    a.drag(740, 360, 760, 360)
    close_edit(a, h)
    after = snapshot(a, (450, 250, 1050, 520))
    require(after.tobytes() != before.tobytes(), '확정 편집 변화 없음')
    toolbar(a, 40, 488)
    require(
        snapshot(a, (450, 250, 1050, 520)).tobytes() == before.tobytes(),
        '확정 전체 편집 되돌리기 실패',
    )
    toolbar(a, 120, 488)
    require(
        snapshot(a, (450, 250, 1050, 520)).tobytes() == after.tobytes(),
        '확정 전체 편집 다시 실행 실패',
    )
    require(
        before.crop((350, 0, 601, 271)).tobytes()
        == after.crop((350, 0, 601, 271)).tobytes(),
        '다른 상자 출력 변경',
    )
    return '내용·색·폭 수정 확정 후 한 번씩 되돌리기/다시 실행 출력 완전 일치; 별도 사각형·순서 미확인'


@case('HIST-04')
def deletion_history(a, key, folder):
    before = committed_setup(a)
    h = reopen(a)
    toolbar(a, 146, 578)
    wait(lambda: not gui.IsWindow(h), '삭제 후 편집 창 잔존')
    deleted = snapshot(a, (450, 250, 1050, 520))
    require(deleted.tobytes() != before.tobytes(), '삭제 출력 변화 없음')
    for redo, expected in [(False, before), (True, deleted), (False, before)]:
        toolbar(a, 120 if redo else 40, 488)
        require(
            snapshot(a, (450, 250, 1050, 520)).tobytes() == expected.tobytes(),
            '삭제 이력 복원 실패',
        )
    h = reopen(a)
    choose(a, h)
    a.send(h, wc.WM_CHAR, 8)
    wait(lambda: value(h) == '', '전체 내용 삭제 실패')
    close_edit(a, h)
    require(
        snapshot(a, (450, 250, 1050, 520)).tobytes() == deleted.tobytes(),
        '빈 내용 확정 삭제 불일치',
    )
    toolbar(a, 40, 488)
    require(
        snapshot(a, (450, 250, 1050, 520)).tobytes() == before.tobytes(),
        '빈 내용 삭제 복구 실패',
    )
    return '삭제/복구/재삭제/복구 및 전체 삭제 확정 후 복구 픽셀 일치; 다른 상자 포함, 별도 도형 미확인'


@case('HIST-06')
def committed_branch(a, key, folder):
    before = committed_setup(a)
    toolbar(a, 40, 488)
    without_b = snapshot(a, (450, 250, 1050, 520))
    h = reopen(a)
    close_edit(a, h)
    h = reopen(a)
    choose(a, h)
    write(a, h, '취소')
    close_edit(a, h, True)
    toolbar(a, 120, 488)
    require(
        snapshot(a, (450, 250, 1050, 520)).tobytes() == before.tobytes(),
        '무변경/취소 편집이 다시 실행 이력 제거',
    )
    toolbar(a, 40, 488)
    toolbar(a, 120, 147)
    a._extra_text_mode = False
    a.mouse(wc.WM_LBUTTONDOWN, 600, 460, 1)
    a.mouse(wc.WM_MOUSEMOVE, 650, 480, 1)
    a.mouse(wc.WM_LBUTTONUP, 700, 460)
    drawn = snapshot(a, (450, 250, 1050, 520))
    toolbar(a, 120, 360, False)
    require(
        snapshot(a, (450, 250, 1050, 520)).tobytes() == drawn.tobytes(),
        '새 자유선 뒤 이전 상자 다시 실행됨',
    )
    require(
        drawn.crop((350, 0, 601, 200)).tobytes()
        == without_b.crop((350, 0, 601, 200)).tobytes(),
        '삭제했던 B 재출현',
    )
    return '무변경/취소 편집 뒤 B 다시 실행과 새 자유선 뒤 분기 폐기 픽셀 확인; 사각형 사전 조건 미포함'


def font_dialog(a):
    toolbar(a, 80, 316)
    h = a.dialog('글꼴')
    from windows_ui import children

    fields = children(h)
    require(0x470 in fields and 0x472 in fields, '글꼴 대화상자 컨트롤 없음')
    return h, fields


def font_size(a, points, font=None):
    from scenarios import button

    h, fields = font_dialog(a)
    if font:
        gui.SendMessage(fields[0x470], wc.CB_SELECTSTRING, -1, font)
        a.send(h, wc.WM_COMMAND, 0x470 | (1 << 16), fields[0x470])
    gui.SendMessage(fields[0x472], wc.WM_SETTEXT, 0, str(points))
    a.send(h, wc.WM_COMMAND, 0x472 | (5 << 16), fields[0x472])
    button(a, h, 1)
    wait(lambda: not gui.IsWindow(h), '글꼴 확인 실패')


@case('FMT-01')
def installed_font(a, key, folder):
    h = create(a, '한글 ABC')
    font_size(a, 27, '굴림')
    require(value(h) == '한글 ABC', '글꼴 변경 중 본문 변경')
    close_edit(a, h)
    before = snapshot(a)
    h = reopen(a)
    dialog, fields = font_dialog(a)
    require(value(fields[0x470]) == '굴림', '재편집 글꼴 소실')
    require(value(fields[0x472]) == '27', '재편집 크기 소실')
    from scenarios import button

    button(a, dialog, 2)
    wait(lambda: not gui.IsWindow(dialog), '글꼴 취소 실패')
    close_edit(a, h)
    require(
        snapshot(a).tobytes() == before.tobytes(),
        '글꼴 대화상자 취소 시 출력 변경',
    )
    return '굴림 27pt 선택·확정·재편집 대화상자 글꼴/크기 및 출력 픽셀 보존 확인; 도구막대 36px 표시는 미관측'


@case('FMT-02')
def size_boundaries(a, key, folder):
    h = create(a, '크기')
    close_edit(a, h)
    initial = snapshot(a)
    h = reopen(a)
    toolbar(a, 150, 354)
    close_edit(a, h)
    bigger = snapshot(a)
    require(bigger.tobytes() != initial.tobytes(), '크기 증가 출력 변화 없음')
    h = reopen(a)
    toolbar(a, 30, 354)
    close_edit(a, h)
    require(
        snapshot(a).tobytes() == initial.tobytes(),
        '크기 증가 후 감소 복원 실패',
    )
    for points, x in [(6, 30), (108, 150)]:
        h = reopen(a)
        font_size(a, points)
        close_edit(a, h)
        boundary = snapshot(a)
        h = reopen(a)
        toolbar(a, x, 354)
        close_edit(a, h)
        require(
            snapshot(a).tobytes() == boundary.tobytes(),
            '최소/최대 크기 경계 초과',
        )
    return '크기 +/- 출력 복원 및 6pt/108pt 지정 뒤 경계 버튼 출력 불변 확인; px 숫자·버튼 비활성 색상 미관측'


@case('TXT-06')
def select_over_text(a, key, folder):
    h = create(a, '선택 시험', (145, 100, 335, 185))
    choose(a, h, len(value(h)), len(value(h)))
    write(a, h, ' 중')
    toolbar(a, 40, 533)
    a._extra_text_mode = False
    wait(lambda: not gui.IsWindow(h), '영역 도구 전환 시 편집 미확정')
    a.drag(100, 60, 400, 236)
    require(
        not gui.FindWindowEx(a.h, 0, 'Edit', None),
        '글자 위 드래그가 재편집 실행',
    )
    a.key(27)
    time.sleep(0.1)
    require(
        gui.IsWindow(a.h) and not a.output.exists(),
        '선택 취소 시 종료 또는 복사',
    )
    a._extra_text_mode = True
    h = reopen(a, 170, 125)
    require(
        '선택 시험' in value(h) and ' 중' in value(h), '선택 취소 시 글 소실'
    )
    close_edit(a, h)
    return '편집 중 영역 도구 버튼 전환·글자 위 범위 선택·Esc 후 편집 유지와 fixture 복사 없음; Ctrl+R·실제 클립보드 미확인'


@case('BOX-10')
def zoom_resize(a, key, folder):
    h = create(a)
    toolbar(a, 146, 430)
    close_edit(a, h)
    before = ink(snapshot(a))
    h = reopen(a)
    a.mouse(wc.WM_MOUSEWHEEL, 500, 300, 360 << 16)
    a.mouse(wc.WM_RBUTTONDOWN, 600, 400, 2)
    a.mouse(wc.WM_MOUSEMOVE, 680, 440, 2)
    a.mouse(wc.WM_RBUTTONUP, 680, 440)
    a.drag(1060, 460, 1100, 460)
    toolbar(a, 140, 24)
    close_edit(a, h)
    after = ink(snapshot(a))
    require(
        after[0] - before[0] == 20 and after[1] == before[1],
        '확대/이동 후 오른쪽 조절점 원본 좌표 오류',
    )
    return '200% 확대·80/40px 보기 이동 후 화면상 40px 우측 조절, 원복 시 오른쪽 정렬 글자 20px 이동; 상자 다른 세 변 좌표 미관측'


@case('BOX-11')
def wrapping(a, key, folder):
    h = create(a, '자동 줄바꿈 확인 문장입니다', (500, 300, 900, 440))
    close_edit(a, h)
    wide = snapshot(a)
    h = reopen(a)
    a.drag(900, 370, 620, 370)
    close_edit(a, h)
    narrow = snapshot(a)
    require(wide.tobytes() != narrow.tobytes(), '폭 축소 줄바꿈 출력 변화 없음')
    h = reopen(a, 530, 330)
    a.drag(620, 370, 900, 370)
    close_edit(a, h)
    require(
        snapshot(a).tobytes() == wide.tobytes(), '폭 복원 후 줄바꿈 출력 미복원'
    )
    return '400px에서 120px 폭 축소 후 줄바꿈 픽셀 변화와 폭 복원 출력 완전 일치; 화면 경계 이동·높이 증가·캐럿 스크롤 미확인'
