"""실제 창의 입력부터 합성 장치로 내보낸 결과까지 독립 실행한다."""

import time
import win32con as wc
import win32gui as gui
from windows_ui import children, require, wait
from video_checks import inspect_video

CASES = {}


def case(*ids):
    def register(fn):
        for key in ids:
            require(key not in CASES, '중복 시험 ID')
            CASES[key] = fn
        return fn

    return register


def button(app, dialog, index):
    app.send(children(dialog)[index], wc.BM_CLICK)


def read(h, msg, value=0):
    return gui.SendMessageTimeout(h, msg, value, 0, 2, 2000)[1]


def changed(image, bounds=(30, 24, 270, 150)):
    left, top, right, bottom = bounds
    require(
        0 <= left < right <= image.width and 0 <= top < bottom <= image.height,
        '이미지 외부 픽셀 판정 금지',
    )
    return sum(
        color != (255, 255, 255) for color in image.crop(bounds).getdata()
    )


def text_pixels(image):
    # FLOW-01의 빨간 사각형 테두리 안쪽만 검사한다.
    count = changed(image, (55, 45, 220, 125))
    require(count > 30, '글자 출력 누락')
    return count


def box(a):
    a.menu(40, 90)
    a.drag(150, 100, 330, 190)


@case('BOOT-04', 'BOOT-07', 'COPY-09', 'COPY-10', 'SEL-05')
def closing(a, key, folder):
    if key == 'BOOT-04':
        _, _, w, h = gui.GetClientRect(a.h)
        x, y = w // 2, h // 2
        a.mouse(wc.WM_LBUTTONDOWN, x, y, 1)
        time.sleep(1.15)  # 시작 안내 만료 시점을 넘겨 드래그 유지
        a.mouse(wc.WM_LBUTTONUP, x + 99, y + 49)
        im = a.finish((100, 50))
        require(im.getcolors() == [(5000, (255, 255, 255))], '안내 잔상')
        return '안내 만료 후 100×50 출력, 잔상 없음'
    if key == 'SEL-05':
        a.select()
        a.drag(200, 200, 500, 300, True)
        a.key(27)
        a.key(27)
    elif key == 'COPY-10':
        box(a)
        a.menu(145, 500)
    else:
        if key == 'COPY-09':
            a.mouse(wc.WM_LBUTTONDOWN, 100, 60, 1)
        a.send(a.h, wc.WM_SYSKEYDOWN, wc.VK_F4, 1 << 29)
    a.exit()
    require(not a.output.exists(), '종료 중 잘못된 복사')
    return '복사 없이 프로세스 정상 종료'


@case(
    'SEL-01',
    'SEL-02',
    'SEL-03',
    'SEL-04',
    'SEL-06',
    'SEL-07',
    'VIEW-03',
    'VIEW-06',
    'VIEW-07',
    'VIEW-08',
    'COPY-01',
    'COPY-02',
    'COPY-03',
)
def selection(a, key, folder):
    if key == 'SEL-07':
        a.drag(100, 60, 400, 60)
        a.finish((301, 1))
        return '한 행 301×1'
    if key == 'SEL-03':
        a.key(13)
        a.drag(130, 130, 130, 130)
        a.key(13)
    if key == 'SEL-04':
        a.drag(180, 200, 450, 410)
    if key == 'SEL-06':
        a.drag(180, 200, 450, 410)
        a.menu(40, 90)
        a.key(13)
        a.key(ord('S'))
    if key in ('VIEW-03', 'VIEW-07', 'VIEW-08'):
        for delta in [60, 60, 240] if key == 'VIEW-03' else [120] * 3:
            a.mouse(wc.WM_MOUSEWHEEL, 100, 60, delta << 16)
        if key == 'VIEW-08':
            a.menu(138, 24)
    if key == 'VIEW-06':
        a.mouse(wc.WM_LBUTTONDOWN, 100, 60, 1)
        a.mouse(wc.WM_MOUSEWHEEL, 100, 60, 120 << 16)
        a.mouse(wc.WM_LBUTTONUP, 400, 236)
    elif key in ('VIEW-03', 'VIEW-07'):
        a.drag(700, 412, 100, 60)
        a.mouse(wc.WM_MOUSEWHEEL, 100, 60, 120 << 16)
    elif key == 'SEL-02':
        a.drag(400, 236, 100, 60)
    else:
        a.drag(100, 60, 400, 236)
    if key == 'COPY-03':
        a.drag(280, 260, 280, 260)
        a.exit()
        im = a.image()
    else:
        if key == 'COPY-02':
            a.drag(365, 260, 365, 260)
            first = a.image()
            require(gui.IsWindow(a.h), '복사 후 편집 종료')
            a.output.unlink()
        im = a.finish()
        if key == 'COPY-02':
            require(first.tobytes() == im.tobytes(), '재복사 불일치')
    require(changed(im) == 0, '편집 UI가 출력에 남음')
    return '301×177 네 모서리 일치, 중앙 배경 보존'


@case(
    'DRAW-01',
    'DRAW-02',
    'DRAW-03',
    'DRAW-04',
    'DRAW-09',
    'DRAW-10',
    'DRAW-11',
    'BAR-04',
    'LIVE-02',
    'LIVE-04',
    'SAVE-01',
)
def drawing(a, key, folder):
    if key == 'DRAW-02':
        a.menu(120, 90)
        a.menu(50, 258)
        a.menu(40, 315)
        a.drag(330, 190, 150, 100)
    elif key in ('DRAW-03', 'DRAW-04'):
        a.menu(40 if key == 'DRAW-03' else 120, 147)
        a.mouse(wc.WM_LBUTTONDOWN, 150, 100, 1)
        a.mouse(wc.WM_MOUSEMOVE, 200, 180, 1)
        a.mouse(wc.WM_LBUTTONUP, 330, 190)
    elif key == 'DRAW-09':
        a.menu(40, 90)
        a.drag(150, 100, 150, 100)
        a.drag(150, 100, 330, 190, True)
    else:
        box(a)
    if key == 'BAR-04':
        a.key(9)
        x, y = a.x + 20, a.y + 95
        a.drag(x, y, x + 100, y + 50)
        a.key(ord('S'))
        a.drag(x - 5, y - 5, x + 105, y + 55)
        a.key(9)
        im = a.finish((111, 61))
        require(
            im.getpixel((5, 25)) == (244, 63, 70),
            '숨긴 도구막대 자리 마킹 실패',
        )
        return 'Tab으로 숨긴 메뉴 자리에서 그린 사각형 확인'
    if key in ('DRAW-10', 'DRAW-11'):
        a.menu(40, 360)
        if key == 'DRAW-10':
            a.select()
            a.drag(365, 260, 365, 260)
            require(changed(a.image()) == 0, '되돌리기 후 마킹 잔존')
            a.output.unlink()
        if key == 'DRAW-11':
            a.menu(120, 90)
            a.drag(150, 100, 330, 190)
        a.menu(120, 360)
    a.select()
    if key.startswith('LIVE'):
        a.menu(40, 500)
        h = a.dialog('실화면')
        button(a, h, 2 if key == 'LIVE-02' else 1)
        a.overlay()
        if key == 'LIVE-04':
            a.select()
    if key == 'SAVE-01':
        a.menu(90, 500)
        button(a, a.dialog('녹화'), 2)
        a.overlay()
    im = a.finish()
    count = changed(im)
    if key in ('LIVE-04', 'DRAW-09'):
        require(count == 0, '이전 마킹 잔존')
    elif key in ('DRAW-02', 'DRAW-11'):
        require(
            count > 100 and im.getpixel((50, 40)) == (255, 255, 255),
            '타원 윤곽 오류',
        )
        if key == 'DRAW-02':
            require((57, 134, 255) in im.getdata(), '파란색 누락')
    elif key in ('DRAW-03', 'DRAW-04'):
        require(count > 100, '경로 누락')
        bend = im.getpixel((100, 120)) != (255, 255, 255)
        require(bend == (key == 'DRAW-04'), '직선과 자유선의 꺾임 불일치')
    else:
        require(
            im.getpixel((50, 80)) == (244, 63, 70)
            and im.getpixel((140, 85)) == (255, 255, 255),
            '사각형 테두리 또는 내부 불일치',
        )
    return f'301×177 모서리 일치, 중앙 변경 {count}픽셀'


@case('KEY-01', 'KEY-02', 'KEY-03', 'KEY-04')
def shortcuts(a, key, folder):
    a.menu(120, 540)
    h = a.dialog('단축키')
    fields = children(h)
    defaults = [594, 338, 340, 325, 0, 0, 0, 0]
    require(
        [read(fields[1100 + i], 0x402) for i in range(8)] == defaults,
        '기본 키 불일치',
    )
    if key == 'KEY-01':
        button(a, h, 2)
    else:
        for i, code in enumerate([112, 55, 114, 115, 65, 117, 835, 121]):
            read(fields[1100 + i], 0x401, code)
        button(a, h, 2 if key == 'KEY-04' else 1)
    wait(lambda: not gui.IsWindow(h), '설정 창 닫기 실패')
    path = folder / 'shortcuts.ini'
    if key in ('KEY-01', 'KEY-04'):
        require(not path.exists(), '취소한 설정이 저장됨')
        a.select()
        a.finish()
        return '8개 기본값 일치, 취소 후 설정 파일 미생성'
    require(path.exists(), '설정 저장 누락')
    a.key(55)
    a.drag(150, 100, 330, 190)
    a.key(112)
    a.drag(100, 60, 400, 236)
    a.key(121)
    a.exit()
    require(changed(a.image()) > 100, '변경한 키로 그리기 실패')
    return '사용자 키로 사각형·선택·종료 및 설정 저장'


def verify_restart(a):
    a.menu(120, 540)
    fields = children(a.dialog('단축키'))
    require(
        [read(fields[1100 + i], 0x402) for i in range(8)]
        == [112, 55, 114, 115, 65, 117, 835, 121],
        '재실행 후 8개 설정 불일치',
    )


@case(
    'REC-01',
    'REC-02',
    'REC-04',
    'REC-05',
    'REC-06',
    'REC-07',
    'TIME-01',
    'TIME-02',
    'TIME-03',
    'TIME-04',
    'TIME-05',
    'TIME-06',
    'AUD-01',
    'AUD-02',
    'AUD-03',
    'AUD-04',
    'SAVE-02',
    'SAVE-08',
    'FLOW-05',
)
def recording(a, key, folder):
    w, h = {
        'REC-07': (33, 33),
        'REC-06': (301, 177),
        'FLOW-05': (301, 177),
    }.get(key, (320, 180))
    if key in ('FLOW-05', 'SAVE-08'):
        box(a)
        a.key(ord('S'))
    if key != 'REC-01':
        a.drag(100, 60, 99 + w, 59 + h)
    a.menu(90, 500)
    settings = a.dialog('녹화')
    fields = children(settings)
    for index, value in [
        (1300, key == 'REC-01'),
        (1301, key != 'REC-01'),
        (1304, True),
        (1305, True),
        (1306, False),
        (1307, False),
    ]:
        require(
            read(fields[index], wc.BM_GETCHECK) == value,
            f'옵션 {index} 초기값 오류',
        )
    if key == 'REC-04':
        button(a, settings, 1300)
        wait(lambda: read(fields[1300], wc.BM_GETCHECK), '전체 화면 전환 실패')
        _, _, w, h = gui.GetClientRect(a.h)
    if key in ('REC-01', 'REC-02'):
        for index in range(1304, 1308):
            for value in [index >= 1306, index < 1306]:
                button(a, settings, index)
                wait(
                    lambda: read(fields[index], wc.BM_GETCHECK) == value,
                    '옵션 전환 실패',
                )
        button(a, settings, 2)
        wait(lambda: not gui.IsWindow(settings), '설정 취소 실패')
        a.overlay()
        return '전체/선택 기본값, 네 옵션 토글 및 취소 확인'
    countdown = key in ('TIME-01', 'TIME-02')
    button(a, settings, 1304)
    if not countdown:
        button(a, settings, 1305)
    system = key in ('AUD-02', 'AUD-04')
    mic = key in ('AUD-03', 'AUD-04')
    if system:
        button(a, settings, 1306)
    if mic:
        button(a, settings, 1307)
    start = time.monotonic()
    button(a, settings, 1)
    wait(lambda: not gui.IsWindow(settings), '녹화 설정 종료 실패')
    control = a.dialog('녹화')
    pause = children(control)[1311]
    path = folder / '시험 녹화.MP4'
    if countdown:
        require(not gui.IsWindowEnabled(pause), '카운트다운 도중 일시정지 활성')
    if key == 'TIME-02':
        button(a, control, 2)
        wait(lambda: not gui.IsWindow(control), '취소 실패')
        a.overlay()
        require(not path.exists(), '취소 후 MP4 생성')
        return '카운트다운 취소 후 파일 없음'
    wait(lambda: gui.IsWindowEnabled(pause), '녹화 시작 실패', 10)
    elapsed = time.monotonic() - start
    require(
        elapsed >= 2.8 if countdown else elapsed < 3, '카운트다운 시간 불일치'
    )
    duration = 10 if system or mic else 5
    time.sleep(duration)  # 시나리오의 녹화 구간
    if key in ('TIME-04', 'TIME-05'):
        button(a, control, 1311)
        wait(lambda: '재개' in gui.GetWindowText(pause), '일시정지 전환 실패')
        time.sleep(5 if key == 'TIME-04' else 3)
        if key == 'TIME-04':
            button(a, control, 1311)
            wait(lambda: '일시정지' in gui.GetWindowText(pause), '재개 실패')
            time.sleep(5)
            duration = 10
    if key == 'TIME-06':
        a.send(control, wc.WM_CLOSE)
    else:
        button(a, control, 2)
    wait(lambda: not gui.IsWindow(control), '저장 지연', 25)
    a.overlay()
    require(path.exists(), '녹화 파일 누락')
    if key in ('FLOW-05', 'SAVE-08'):
        im = a.finish((w, h))
        require(changed(im) > 100, '녹화 후 마킹 소실')
    detail = inspect_video(path, w + w % 2, h + h % 2, duration, system or mic)
    if key in ('REC-04', 'REC-05', 'REC-06', 'REC-07'):
        import subprocess

        frames = subprocess.run(
            [
                'ffmpeg',
                '-v',
                'error',
                '-nostdin',
                '-protocol_whitelist',
                'file',
                '-i',
                str(path),
                '-vf',
                'fps=2,scale=1:1,format=gray',
                '-f',
                'rawvideo',
                '-',
            ],
            check=True,
            capture_output=True,
            timeout=30,
        ).stdout
        require(
            len(frames) >= 7 and max(frames) - min(frames) > 60,
            '움직임 없는 영상',
        )
        detail += ' 프레임 밝기 변화 확인'
    if system or mic:
        detail += ' ' + tones(path, system, mic)
    return detail


def tones(path, system, mic):
    import array
    import cmath
    import subprocess

    cmd = [
        'ffmpeg',
        '-v',
        'error',
        '-nostdin',
        '-protocol_whitelist',
        'file',
        '-ss',
        '1',
        '-i',
        str(path),
        '-t',
        '1',
        '-ac',
        '1',
        '-ar',
        '48000',
        '-f',
        's16le',
        '-',
    ]
    data = subprocess.run(
        cmd, timeout=20, capture_output=True, check=True
    ).stdout
    samples = array.array('h', data)
    require(len(samples) == 48000, '음원 검사 구간 부족')
    evidence = []
    for freq, present in [(1000, system), (440, mic)]:
        step = -2j * cmath.pi * freq / len(samples)
        amplitude = (
            2
            * abs(sum(v * cmath.exp(step * i) for i, v in enumerate(samples)))
            / len(samples)
        )
        require(
            amplitude > 800 if present else amplitude < 100,
            f'{freq}Hz 입력 분리 실패',
        )
        evidence.append(f'{freq}Hz 진폭 {amplitude:.1f}')
    return ', '.join(evidence)


@case('TXT-01', 'TXT-02', 'TXT-03', 'TXT-07', 'TXT-08', 'IME-03', 'FLOW-01')
def text(a, key, folder):
    if key == 'FLOW-01':
        box(a)
    a.menu(60, 200)
    if key == 'TXT-01':
        a.drag(145, 100, 145, 100)
    elif key == 'TXT-02':
        a.drag(335, 185, 145, 100)
    else:
        a.drag(145, 100, 335, 185)
    h = wait(lambda: gui.FindWindowEx(a.h, 0, 'Edit', None), '글상자 없음')
    value = '' if key == 'TXT-03' else '테스트 ST'
    for char in value:
        a.send(h, wc.WM_CHAR, ord(char))
    wait(lambda: read(h, wc.WM_GETTEXTLENGTH) == len(value), '입력 길이 오류')
    a.send(h, wc.WM_KEYDOWN, 27 if key == 'TXT-07' else 13)
    wait(lambda: not gui.IsWindow(h), '글 편집 종료 실패')
    a.select()
    if key == 'TXT-08':
        a.mouse(wc.WM_MOUSEWHEEL, 100, 60, 120 << 16)
    im = a.finish()
    count = changed(im)
    if key in ('TXT-03', 'TXT-07'):
        require(count == 0, '빈 상자 또는 취소 글자 잔존')
    else:
        count = text_pixels(im)
        if key == 'FLOW-01':
            require(
                im.getpixel((50, 80)) == (244, 63, 70), '글 입력 후 도형 소실'
            )
    return f'글자 {len(value)}개 입력, 검사 영역 변경 {count}픽셀'


@case(
    'UPD-01',
    'UPD-02',
    'UPD-03',
    'UPD-04',
    'UPD-05',
    'UPD-06',
    'UPD-07',
    'UPD-08',
    'UPD-09',
    'UPD-12',
    'UPD-13',
)
def updates(a, key, folder):
    import hashlib
    import json
    from pathlib import Path
    import tomllib

    manifest = Path(__file__).resolve().parents[2] / 'Cargo.toml'
    current = (
        'v'
        + tomllib.loads(manifest.read_text(encoding='utf8'))['package'][
            'version'
        ]
    )
    body = b'x' * 1234
    asset = dict(
        name='Picagil.exe',
        id=42,
        size=len(body),
        state='uploaded',
        digest='sha256:' + hashlib.sha256(body).hexdigest(),
    )
    meta = dict(
        tag_name='v9.10.0', draft=False, prerelease=False, assets=[asset]
    )
    latest = folder / 'latest'
    box(a)
    a.select()

    def check(expected, status=200, **changes):
        if status:
            payload = json.dumps(dict(meta, **changes)).encode()
            latest.write_bytes(str(status).encode() + payload)
        a.menu(40, 540)
        h = a.dialog('업데이트')
        fields = children(h)

        def labels():
            return ' '.join(gui.GetWindowText(fields[i]) for i in (1320, 1330))

        offer = expected == 'v9.10.0'

        # 제목, 설명, 버튼을 순차 갱신하므로 세 조건이 함께 성립할 때 판정한다.
        def ready():
            text = labels()
            return (
                expected in text
                and bool(gui.IsWindowEnabled(fields[1])) == offer
                and (not offer or (current in text and 'MB' in text))
            )

        wait(ready, '업데이트 안내 또는 교체 버튼 상태 불일치 ' + expected)
        if offer:
            if key in ('UPD-12', 'UPD-13'):
                button(a, h, 1)
                target = 'SHA-256' if key == 'UPD-12' else 'Windows x64'
                wait(lambda: target in labels(), '잘못된 실행 파일 거부 실패')
        button(a, h, 2)
        wait(lambda: not gui.IsWindow(h), '업데이트 창 종료 지연')

    if key in ('UPD-01', 'UPD-02'):
        check('연결할 수 없습니다', 0)
        if key == 'UPD-02':
            check('최신 버전', tag_name=current)
    elif key in ('UPD-03', 'UPD-04'):
        (folder / 'repo').write_bytes(b'200' if key == 'UPD-03' else b'404')
        check(
            '등록된 정식 버전' if key == 'UPD-03' else '찾을 수 없습니다', 404
        )
    elif key == 'UPD-05':
        for status in (403, 429):
            check('요청이 제한', status)
        check('최신 버전', tag_name=current)
    elif key == 'UPD-06':
        for tag in (current, 'v0.0.1'):
            check('최신 버전', tag_name=tag)
    elif key == 'UPD-07':
        for invalid in [
            dict(draft=True),
            dict(prerelease=True),
            dict(tag_name='bad'),
        ]:
            check('확인 필요', **invalid)
    elif key == 'UPD-09':
        for invalid in [
            [],
            [dict(asset, state='new')],
            [dict(asset, size=33554433)],
            [dict(asset, digest=None)],
        ]:
            check('확인 필요', assets=invalid)
    else:
        (folder / 'asset').write_bytes(
            b'200' + (b'z' + body[1:] if key == 'UPD-12' else body)
        )
        check('v9.10.0')
    require(changed(a.finish()) > 100, '업데이트 창 종료 후 기존 편집 소실')
    return '격리 응답의 안내·버튼 상태 확인, 기존 마킹 복사 성공'


@case('BAR-01', 'BAR-03', 'BAR-06')
def move(a, key, folder):
    x, y = a.x + 90, a.y + 14
    dx, dy = (-240, 60) if key != 'BAR-06' else (-a.x - 70, -a.y - 10)
    a.drag(x, y, x + dx, y + dy, key == 'BAR-03')
    if key == 'BAR-06':
        a.x = a.y = 0
    elif key != 'BAR-03':
        a.x += dx
        a.y += dy
    a.menu(120, 540)
    h = a.dialog('단축키')
    button(a, h, 2)
    wait(lambda: not gui.IsWindow(h), '설정 취소 실패')
    a.menu(145, 500)
    a.exit()
    return '이동·취소 뒤 예상 메뉴 위치에서 설정 및 닫기 성공'


@case('KEY-05', 'KEY-06', 'KEY-07')
def invalid_key(a, key, folder):
    a.menu(120, 540)
    h = a.dialog('단축키')
    fields = children(h)
    read(fields[1104], 0x401, {'KEY-05': 116, 'KEY-06': 83, 'KEY-07': 46}[key])
    if key == 'KEY-05':
        read(fields[1105], 0x401, 116)
    button(a, h, 1)

    def error_box():
        msg = a.find('#32770', '단축키')
        return msg if msg and msg != h else None

    alert = wait(error_box, '단축키 오류 안내 누락')
    require(not (folder / 'shortcuts.ini').exists(), '잘못된 설정 저장')
    a.send(alert, wc.WM_CLOSE)
    wait(lambda: not gui.IsWindow(alert), '안내 확인 실패')
    read(fields[1104], 0x401, 117)
    button(a, h, 1)
    wait(lambda: not gui.IsWindow(h), '키 정정 후 저장 실패')
    require((folder / 'shortcuts.ini').exists(), '정정한 설정 미저장')
    return '잘못된 키 저장 거부, F6 정정 후 저장 확인'
