"""미실행 미디어 사례의 격리 창 조작. 실제 장치 판정은 포함하지 않는다."""

import array
import cmath
import math
import subprocess
import time

import win32con as wc
import win32gui as gui
import win32process as wp

from scenarios import case, button, read, box, changed
from windows_ui import children, require, wait
from video_checks import inspect_video


def alert(a, expected):
    def find():
        found = []

        def visit(h, _):
            if (
                wp.GetWindowThreadProcessId(h)[1] == a.pid
                and gui.IsWindowVisible(h)
                and gui.GetClassName(h) == '#32770'
            ):
                text = ' '.join(
                    gui.GetWindowText(c) for c in children(h).values()
                )
                if expected in text:
                    found.append((h, text))

        gui.EnumWindows(visit, None)
        return found[0] if found else None

    h, text = wait(find, '오류 안내 누락: ' + expected, 15)
    if 1 in children(h):
        button(a, h, 1)
    else:
        a.send(h, wc.WM_CLOSE)
    wait(lambda: not gui.IsWindow(h), '오류 안내 닫기 실패')
    return text


def setup(a, system=False, mic=False):
    a.menu(90, 500)
    h = a.dialog('녹화')
    fields = children(h)
    for index, value in [
        (1304, False),
        (1305, False),
        (1306, system),
        (1307, mic),
    ]:
        if bool(read(fields[index], wc.BM_GETCHECK)) != value:
            button(a, h, index)
            wait(
                lambda i=index, v=value: (
                    bool(read(fields[i], wc.BM_GETCHECK)) == v
                ),
                '녹화 옵션 전환 실패',
            )
    return h


def start(a, system=False, mic=False):
    return begin(a, setup(a, system, mic))


def begin(a, settings):
    button(a, settings, 1)
    wait(lambda: not gui.IsWindow(settings), '녹화 설정 닫기 실패')
    panel = a.dialog('녹화')
    wait(
        lambda: (
            1311 in children(panel)
            and gui.IsWindowEnabled(children(panel)[1311])
        ),
        '녹화 시작 실패',
        10,
    )
    return panel


def stop(a, panel):
    button(a, panel, 2)
    wait(lambda: not gui.IsWindow(panel), '녹화 마무리 지연', 25)
    a.overlay()


def output(folder):
    return folder / '시험 녹화.MP4'


def clean(folder):
    require(not list(folder.glob('.picagil-*.mp4')), '실패 임시 파일 잔존')


def pcm(path, offset, seconds=1):
    data = subprocess.run(
        [
            'ffmpeg',
            '-v',
            'error',
            '-nostdin',
            '-protocol_whitelist',
            'file',
            '-ss',
            str(offset),
            '-i',
            str(path),
            '-t',
            str(seconds),
            '-ac',
            '1',
            '-ar',
            '48000',
            '-f',
            's16le',
            '-',
        ],
        capture_output=True,
        check=True,
        timeout=20,
    ).stdout
    samples = array.array('h', data)
    require(len(samples) >= int(seconds * 47000), '오디오 분석 구간 부족')
    return math.sqrt(sum(v * v for v in samples) / len(samples))


def edit_text(h):
    buffer = gui.PyMakeBuffer(1024)
    _, length = gui.SendMessageTimeout(h, wc.WM_GETTEXT, 512, buffer, 2, 2000)
    return bytes(buffer)[: length * 2].decode('utf-16-le')


@case('LIVE-03', 'LIVE-06')
def live(a, key, folder):
    if key == 'LIVE-03':
        a.menu(60, 200)
        a.drag(145, 100, 335, 185)
        edit = wait(
            lambda: gui.FindWindowEx(a.h, 0, 'Edit', None), '글상자 없음'
        )
        for char in '초안 LIVE-03':
            a.send(edit, wc.WM_CHAR, ord(char))
        wait(
            lambda: read(edit, wc.WM_GETTEXTLENGTH) == len('초안 LIVE-03'),
            '초안 입력 실패',
        )
        _, _, width, height = gui.GetClientRect(a.h)
        scale = min(a.scale, height / 742)
        x = round(width - 160 * scale)
        y = round((height - 718 * scale) / 2 + 656 * scale)
        a.drag(x, y, x, y)
        panel = a.dialog('실화면')
        a.send(panel, wc.WM_CLOSE)
        a.overlay()
        edit = wait(
            lambda: gui.FindWindowEx(a.h, 0, 'Edit', None),
            '복귀 후 초안 편집창 없음',
        )
        require(edit_text(edit) == '초안 LIVE-03', '초안 소실')
        for char in ' 완료':
            a.send(edit, wc.WM_CHAR, ord(char))
        wait(lambda: edit_text(edit) == '초안 LIVE-03 완료', '이어 입력 실패')
        a.send(edit, wc.WM_KEYDOWN, 13)
        wait(lambda: not gui.IsWindow(edit), '글상자 확정 실패')
        a.select()
        require(changed(a.finish()) > 30, '확정 글자 출력 없음')
        return '실화면 X 복귀 후 초안·이어 입력·확정 출력 확인'
    values = []
    for _ in range(3):
        a.menu(40, 500)
        panel = a.dialog('실화면')
        time.sleep(3)
        button(a, panel, 1)
        a.overlay()
        a.select()
        a.drag(365, 260, 365, 260)
        image = a.image()
        values.append(image.getpixel((100, 90))[0])
        a.output.unlink()
    require(values[0] < values[1] < values[2], '순간캡처 원본 갱신 누락')
    box(a)
    a.select()
    require(changed(a.finish()) > 100, '마지막 캡처 마킹 실패')
    return f'3회 순간캡처 합성 갱신 표식 {values}, 마지막 마킹 확인; 실제 시계 제외'


@case('REC-03', 'REC-08', 'REC-09')
def regions(a, key, folder):
    if key == 'REC-08':
        for w, h in [(32, 60), (60, 32)]:
            a.key(ord('S'))
            a.drag(100, 60, 99 + w, 59 + h)
            settings = setup(a)
            button(a, settings, 1)
            alert(a, '33픽셀')
            require(not output(folder).exists(), '잘못된 영역 녹화 생성')
            a.overlay()
        clean(folder)
        return '32×60·60×32 모두 크기 오류, 출력 없음'
    box(a)
    a.select()
    if key == 'REC-03':
        settings = setup(a)
        button(a, settings, 1303)
        wait(lambda: not gui.IsWindow(settings), '영역 지정 진입 실패')
        a.overlay()
        a.mouse(wc.WM_LBUTTONDOWN, 450, 300, 1)
        a.mouse(wc.WM_MOUSEMOVE, 600, 400, 1)
        a.key(27)
        a.mouse(wc.WM_LBUTTONUP, 600, 400)
        settings = setup(a)
        labels = ' '.join(
            gui.GetWindowText(c) for c in children(settings).values()
        )
        require('301' in labels and '177' in labels, '기존 선택 소실')
        button(a, settings, 2)
        a.overlay()
        require(
            not output(folder).exists() and not a.output.exists(),
            '취소 중 녹화·자동 복사',
        )
        require(changed(a.finish()) > 100, '취소 후 기존 마킹 소실')
        return '영역 드래그 Esc 후 기존 선택·마킹 보존, 녹화·자동 복사 없음'
    a.mouse(wc.WM_MOUSEWHEEL, 100, 60, 120 << 16)
    a.mouse(wc.WM_RBUTTONDOWN, 400, 300, wc.MK_RBUTTON)
    a.mouse(wc.WM_MOUSEMOVE, 470, 340, wc.MK_RBUTTON)
    a.mouse(wc.WM_RBUTTONUP, 470, 340)
    panel = start(a)
    time.sleep(5)
    stop(a, panel)
    return (
        inspect_video(output(folder), 302, 178, 5, False)
        + ' 확대·이동 후 원본 영역 크기 확인'
    )


@case('AUD-06')
def stereo(a, key, folder):
    (folder / 'stereo').touch()
    a.drag(100, 60, 419, 239)
    panel = start(a, system=True, mic=True)
    time.sleep(10)
    stop(a, panel)
    path = output(folder)
    detail = inspect_video(path, 320, 180, 10, True)
    data = subprocess.run(
        [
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
            '2',
            '-ar',
            '48000',
            '-f',
            's16le',
            '-',
        ],
        capture_output=True,
        check=True,
        timeout=20,
    ).stdout
    samples = array.array('h', data)
    require(len(samples) == 96000, '스테레오 분석 구간 부족')
    amplitudes = []
    for channel in range(2):
        values = samples[channel::2]
        for frequency in (1000, 440):
            step = -2j * cmath.pi * frequency / 48000
            amplitude = (
                2
                * abs(
                    sum(v * cmath.exp(step * i) for i, v in enumerate(values))
                )
                / len(values)
            )
            expected = frequency == (1000 if channel == 0 else 440)
            require(
                amplitude > 800 if expected else amplitude < 100,
                '좌우 주파수 분리 실패',
            )
            amplitudes.append(round(amplitude, 1))
    clean(folder)
    return (
        detail
        + f' 좌우 1kHz·440Hz 진폭 {amplitudes}; 합성 두 입력의 채널 유지 부분 확인, 시스템 단일 입력·Windows 모노 설정 제외'
    )


@case(
    'TIME-07',
    'AUD-05',
    'AUD-08',
    'AUD-09',
    'SAVE-03',
    'SAVE-04',
    'SAVE-05',
    'SAVE-09',
)
def media(a, key, folder):
    a.drag(100, 60, 419, 239)
    path = output(folder)
    if key in ('SAVE-03', 'SAVE-04', 'AUD-08'):
        marker = folder / {'SAVE-03': 'badext', 'AUD-08': 'noaudio'}.get(
            key, 'unused'
        )
        if key == 'SAVE-04':
            original = '기존 SAVE-04'.encode()
            path.write_bytes(original)
        else:
            marker.touch()
        h = setup(a, system=key == 'AUD-08')
        button(a, h, 1)
        expected = {
            'SAVE-03': '.mp4',
            'SAVE-04': '같은 이름',
            'AUD-08': '장치 없음',
        }[key]
        alert(a, expected)
        if key == 'SAVE-04':
            require(path.read_bytes() == original, '기존 파일 훼손')
            path.rename(folder / '기존 보존.MP4')
            button(a, h, 2)
            wait(lambda: not gui.IsWindow(h), '설정 취소 실패')
        else:
            marker.unlink()
            require(not path.exists(), '실패 최종 파일 생성')
            require(
                not (folder / '시험 녹화.txt').exists(),
                '잘못된 확장자 파일 생성',
            )
            clean(folder)
        a.overlay()
    panel = start(
        a, system=key in ('AUD-05', 'AUD-08', 'SAVE-09'), mic=key == 'AUD-09'
    )
    if key == 'AUD-09':
        time.sleep(5)
        (folder / 'lost').touch()
        require('저장했습니다' in alert(a, '연결 끊김'), '저장 안내 누락')
        a.overlay()
        clean(folder)
        return (
            inspect_video(path, 320, 180, 5, True)
            + ' 5초 후 합성 마이크 read 실패, 원인 안내·편집 복귀·이전 영상 보존 확인'
        )
    if key == 'TIME-07':
        pause = children(panel)[1311]
        for _ in range(5):
            time.sleep(2)
            button(a, panel, 1311)
            wait(
                lambda: '재개' in gui.GetWindowText(pause), '일시정지 전환 실패'
            )
            time.sleep(1)
            button(a, panel, 1311)
            wait(
                lambda: '일시정지' in gui.GetWindowText(pause), '재개 전환 실패'
            )
        time.sleep(2)
        duration = 12
    elif key == 'AUD-05':
        time.sleep(3)
        (folder / 'mute').touch()
        time.sleep(3)
        (folder / 'mute').unlink()
        time.sleep(3)
        duration = 9
    else:
        duration = 15 if key == 'SAVE-09' else 5
        if key == 'SAVE-05':
            original = '경쟁 파일'.encode()
            path.write_bytes(original)
        time.sleep(duration)
    if key == 'SAVE-05':
        button(a, panel, 2)
        text = alert(a, '저장 위치를 변경할 수 없습니다')
        a.overlay()
        require(path.read_bytes() == original, '경쟁 파일 덮어쓰기')
        temps = list(folder.glob('.picagil-*.mp4'))
        require(
            len(temps) == 1 and str(temps[0]) in text, '복구 임시 경로 누락'
        )
        return (
            inspect_video(temps[0], 320, 180, duration, False)
            + ' 경쟁 파일 보존·복구 경로 확인'
        )
    stop(a, panel)
    clean(folder)
    detail = inspect_video(
        path, 320, 180, duration, key in ('AUD-05', 'AUD-08', 'SAVE-09')
    )
    if key == 'AUD-05':
        levels = [pcm(path, t) for t in (1, 4, 7)]
        require(
            levels[0] > 500 and levels[1] < 50 and levels[2] > 500,
            '무음 유지·재개 실패',
        )
        detail += f' 전·중·후 RMS {levels}'
    if key == 'SAVE-09':
        for offset in (0, 7, 14):
            require(pcm(path, offset, 0.5) > 500, '탐색 후 오디오 누락')
        detail += (
            ' 0·7·14초 파일 탐색 후 오디오 확인; 실제 플레이어 수동 판정 제외'
        )
    return detail


@case('SAVE-07')
def low_space(a, key, folder):
    a.drag(100, 60, 419, 239)
    path = output(folder)
    start(a)
    time.sleep(5)
    (folder / 'full').touch()
    require('저장했습니다' in alert(a, '남은 공간'), '저장 안내 누락')
    a.overlay()
    clean(folder)
    detail = inspect_video(path, 320, 180, 5, False)
    path.rename(folder / '첫 녹화.MP4')
    button(a, setup(a), 1)
    alert(a, '남은 공간')
    a.overlay()
    require(not path.exists(), '공간 부족 상태에서 녹화 파일 생성')
    clean(folder)
    (folder / 'full').unlink()
    panel = start(a)
    time.sleep(3)
    stop(a, panel)
    clean(folder)
    inspect_video(path, 320, 180, 3, False)
    return (
        detail
        + ' 합성 공간 부족에서 그때까지의 영상 저장, 새 녹화 거부, 확보 후 재녹화 확인; 실제 용량 제한 볼륨 제외'
    )


@case('SAVE-12')
def split_files(a, key, folder):
    a.drag(100, 60, 419, 239)
    kept = folder / '시험 녹화_002.mp4'
    kept.write_bytes(b'SAVE-12')
    h = setup(a, system=True)
    fields = children(h)
    require(read(fields[1308], wc.BM_GETCHECK), '한 파일 저장이 기본이 아님')
    a.send(fields[1312], wc.EM_SETSEL, 0, -1)
    a.send(fields[1312], wc.WM_CHAR, 8)
    wait(lambda: not gui.IsWindowEnabled(fields[1]), '빈 시간으로 시작 허용')
    a.send(fields[1312], wc.WM_CHAR, ord('1'))
    wait(lambda: gui.IsWindowEnabled(fields[1]), '1분 입력 후 시작 불가')
    require(read(fields[1309], wc.BM_GETCHECK), '나눠 저장 전환 실패')
    panel = begin(a, h)
    time.sleep(65)
    stop(a, panel)
    clean(folder)
    require(kept.read_bytes() == b'SAVE-12', '기존 파일 훼손')
    require(not output(folder).exists(), '번호 없는 파일 생성')
    detail = []
    for number, seconds in (('001', 60), ('003', 5)):
        path = folder / f'시험 녹화_{number}.mp4'
        detail.append(inspect_video(path, 320, 180, seconds, True))
        for offset in (0, seconds - 2):
            require(pcm(path, offset) > 500, '나눈 파일의 소리 누락')
    return ' '.join(detail) + ' 빈 시간 거부, 기존 002 보존 확인'


@case('SAVE-11')
def logoff(a, key, folder):
    import win32event

    a.drag(100, 60, 419, 239)
    panel = start(a)
    time.sleep(5)
    require(
        gui.SendMessage(panel, wc.WM_QUERYENDSESSION, 0, 0), '로그오프 거부'
    )
    gui.SendMessage(panel, wc.WM_ENDSESSION, 1, 0)
    # 응답 직후 Windows가 프로세스를 끝내는 상황을 재현한다.
    wp.TerminateProcess(a.proc, 1)
    require(
        win32event.WaitForSingleObject(a.proc, 10000) == 0, '강제 종료 지연'
    )
    clean(folder)
    return (
        inspect_video(output(folder), 320, 180, 5, False)
        + ' 합성 WM_ENDSESSION 응답 직후 강제 종료해도 저장 확인; 실제 로그오프 제외'
    )


@case('FLOW-08', 'SAVE-10')
def repeated_sessions(a, key, folder):
    import win32event

    a.drag(100, 60, 419, 239)
    if key == 'SAVE-10':
        panel = start(a)
        time.sleep(5)
        a.send(panel, wc.WM_DISPLAYCHANGE, 32, 0)
        a.send(a.h, wc.WM_DISPLAYCHANGE, 32, 0)
        alert(a, '모니터 구성이 변경')
        require(
            win32event.WaitForSingleObject(a.proc, 6000) == 0,
            '구성 변경 안내 후 프로세스 종료 지연',
        )
        require(
            wp.GetExitCodeProcess(a.proc) == 1, '구성 변경 종료 코드 불일치'
        )
        clean(folder)
        path = output(folder)
        require(path.exists(), '구성 변경 중 녹화 결과 누락')
        return (
            inspect_video(path, 320, 180, 5, False)
            + ' 합성 WM_DISPLAYCHANGE 후 재실행 안내·종료 확인; 실제 모니터 변경·재실행 제외'
        )
    durations = []
    for index in range(5):
        a.menu(40, 500)
        panel = a.dialog('실화면')
        button(a, panel, 2)
        wait(lambda: not gui.IsWindow(panel), '반복 실화면 복귀 실패')
        a.overlay()
        panel = start(a, system=True)
        time.sleep(2)
        stop(a, panel)
        path = output(folder)
        saved = folder / f'FLOW-08-{index + 1}.mp4'
        path.rename(saved)
        durations.append(inspect_video(saved, 320, 180, 2, True))
        clean(folder)
    a.menu(145, 500)
    a.exit()
    require(
        len(list(folder.glob('FLOW-08-*.mp4'))) == 5, '독립 저장 파일 수 불일치'
    )
    return '실화면 복귀·합성 오디오 녹화 5회, 독립 MP4 5개 형식·전체 디코딩·프로세스 종료 확인; 실제 장치 반환·작업 관리자·다음 실행 제외'
