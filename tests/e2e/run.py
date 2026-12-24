"""Windows 전용. python -B tests/e2e/run.py [--mutations]"""

import argparse
import collections
import csv
import datetime
import re
import shutil
import subprocess
import sys
import time
import uuid
from pathlib import Path

import fixture
import license_checks

HERE = Path(__file__).resolve().parent
SKIP_REASONS = {
    'BOOT-02': '애니메이션 시간과 크기를 관찰할 독립 화면 장치 필요',
    'BOOT-03': '애니메이션 효과를 끈 별도 Windows 계정 필요',
    'BOOT-05': '시작 안내 중 실제 Shift+R 입력 시점 관찰 필요',
    'COPY-11': '허용된 외부 입력창과 격리된 실제 클립보드 필요',
    'IME-01': '한국어 IME 조합 중 실제 줄바꿈 입력 필요',
    'IME-02': 'IME 조합·키 자동 반복 입력 필요',
    'IME-04': '실제 클립보드를 쓰는 편집 시험 환경 필요',
    'IME-05': '실제 IME 후보 창과 커서 위치 관찰 필요',
    'HIST-02': '한국어 IME 조합 이력 장치 필요',
    'LIVE-01': '격리된 다른 앱에 실제 입력 필요',
    'LIVE-05': '실제 화면 재캡처로 오버레이 제외 판정 필요',
    'LIVE-07': '실제 혼합 DPI 장치와 테마 시각 판정 필요',
    'LIVE-08': '보호 창과 실화면 캡처 환경 필요',
    'REC-10': '실제 시스템 포인터 합성·경계 관찰 필요',
    'REC-11': '실제 시스템 포인터 이동과 비교 필요',
    'AUD-07': '120초 동기 AV 시험 소스와 독립 시간 기준 필요',
    'SAVE-06': '쓰기 제한된 녹화 저장 위치와 파일 선택기 필요',
    'SAVE-07': '고정 용량 제한 시험 볼륨 필요',
    'UPD-18': '워크플로 태그 조건은 별도 수동 시험',
}
REPORT = fixture.ROOT / 'docs' / datetime.date.today().strftime('%Y%m%d')


def elapsed(start):
    return round(time.monotonic() - start, 3)


def reason(error):
    if isinstance(error, AssertionError):
        return str(error)
    if isinstance(error, subprocess.CalledProcessError):
        return f'빌드 실패 코드 {error.returncode}'
    return type(error).__name__


def invoke(desktop, exe, key, work, sessions=None):
    import scenarios

    folder = work / uuid.uuid4().hex
    folder.mkdir()
    if key in ('LIVE-06', 'FLOW-04'):
        (folder / 'frame-id').touch()
    if sessions and key in sessions:
        return 'PARTIAL', sessions[key](desktop, exe, key, folder)
    with desktop.launch(exe, folder) as app:
        app.overlay()
        import win32api

        if win32api.GetSystemMetrics(80) != 1 or app.scale != 1 or app.x < 750:
            return 'SKIP', '단일 모니터와 100% 배율, 충분한 화면 크기 필요'
        detail = scenarios.CASES[key](app, key, folder)
    if key == 'KEY-03':
        with desktop.launch(exe, folder) as app:
            scenarios.verify_restart(app.overlay())
        detail += ', 재실행 후 8개 설정 일치'
    return 'PARTIAL', detail


def incremental(work):
    path = work / 'LICENSE'
    original = path.read_bytes()
    try:
        path.write_bytes(original + b'\n')
        license_checks.check_binary(fixture.build(work), work)
    finally:
        path.write_bytes(original)
        license_checks.check_binary(fixture.build(work), work)


def mutations(desktop, work, record):
    changes = [
        (
            'render.rs',
            'Annotation::Text(text) => self.lettering(g, text, None, 1.0),',
            'Annotation::Text(_) => Ok(()),',
            'FLOW-01',
            '글자 출력 누락',
        ),
        (
            'clipboard.rs',
            'output.copy_from_slice(&input[..3]);',
            'output.copy_from_slice(&[0,0,0]);',
            'SEL-01',
            '모서리 색',
        ),
        (
            'shortcuts.rs',
            "CONTROL | u16::from(b'R'),",
            "CONTROL | u16::from(b'Q'),",
            'KEY-01',
            '기본 키',
        ),
        (
            'record_dialog.rs',
            'checks.unwrap_or([true, true, false, false])',
            'checks.unwrap_or([false, true, false, false])',
            'REC-01',
            '옵션 1304',
        ),
    ]
    for file, before, after, key, expected in changes:
        started = time.monotonic()
        source = work / 'src' / file
        original = source.read_bytes()
        caught = ''
        try:
            fixture.replace(work, file, before, None, after)
            exe = fixture.build(work)
            try:
                invoke(desktop, exe, key, work)
            except AssertionError as error:
                if expected in str(error):
                    caught = str(error)
        finally:
            source.write_bytes(original)
            exe = fixture.build(work)
        status, _ = invoke(desktop, exe, key, work)
        ok = (
            bool(caught)
            and status == 'PARTIAL'
            and source.read_bytes() == original
        )
        record(
            'FAULT-' + key,
            'PASS' if ok else 'FAIL',
            f'{file} 변경 검출 후 복원·재시험 성공 ({caught})'
            if ok
            else '검출 또는 복원 확인 실패',
            elapsed(started),
        )


def execute(work, record, faults):
    fixture.prepare(work)
    start = time.monotonic()
    exe = fixture.build(work)
    try:
        incremental(work)
        record(
            'LIC-03',
            'PASS',
            '별도 사본에서 LICENSE 변경 및 복원 후 매번 PE 내장 원문 일치',
            elapsed(start),
        )
    except Exception as error:
        record('LIC-03', 'FAIL', reason(error), elapsed(start))
        raise
    try:
        import scenarios
        from windows_ui import Desktop
        import pywintypes
    except ImportError:
        record('ENV', 'SKIP', 'pywin32 및 Pillow 설치 필요', 0)
        return
    import extra_capture
    import extra_media
    import extra_text  # 가져올 때 @case 등록
    import extra_colors
    import extra_start
    import extra_keys
    import extra_monitors
    import extra_update

    sessions = {
        **extra_keys.CASES,
        **extra_monitors.CASES,
        **extra_update.CASES,
        **extra_start.CASES,
    }
    fixture.devices(work)
    exe = fixture.upgrade_pair(work)
    try:
        desktop = Desktop()
    except (OSError, pywintypes.error):
        record('ENV', 'SKIP', '비활성 데스크톱 생성 불가', 0)
        return
    for key, fn in {**scenarios.CASES, **sessions}.items():
        start = time.monotonic()
        if (
            fn == scenarios.recording or fn.__module__ == extra_media.__name__
        ) and not all(shutil.which(t) for t in ['ffmpeg', 'ffprobe']):
            record(key, 'SKIP', 'FFmpeg/ffprobe 필요', 0)
            continue
        try:
            status, detail = invoke(desktop, exe, key, work, sessions)
        except extra_capture.SkipCase as error:
            status, detail = 'SKIP', str(error)
        except Exception as error:
            status, detail = 'FAIL', reason(error)
        record(key, status, detail, elapsed(start))
    if faults:
        mutations(desktop, work, record)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument(
        '--mutations',
        action='store_true',
        help='시험 사본에서 결함 검출과 복원 확인',
    )
    args = parser.parse_args()
    cases = {}
    for name in ('system', 'capture', 'text', 'media', 'release'):
        for line in (
            (HERE / (name + '.md')).read_text(encoding='utf8').splitlines()
        ):
            if re.match(r'^\| [A-Z]+-\d+ \|', line):
                key, priority, _, title = [
                    v.strip() for v in line.split('|')[1:5]
                ]
                if key in cases:
                    raise ValueError('중복 ID')
                cases[key] = [priority, title]
    results = {}

    def record(key, status, detail, seconds):
        if re.search(
            r'(?i)(bearer\s|gh[pousr]_|github_pat_|password\s*=|token\s*=)',
            detail,
        ):
            status, detail = 'FAIL', '민감 정보 의심으로 세부 출력 차단'
        results[key] = [status, round(seconds, 3), detail]
        print(key, status, detail, flush=True)

    work = None
    try:
        if sys.platform != 'win32' or not shutil.which('cargo'):
            record('ENV', 'SKIP', 'Windows x64·Cargo 필요', 0)
        else:
            subprocess.run(
                ['cargo', 'build', '--offline', '--locked', '--release'],
                cwd=fixture.ROOT,
                check=True,
                timeout=600,
                capture_output=True,
            )
            exe = (
                fixture.ROOT
                / 'target/x86_64-pc-windows-msvc/release/picagil.exe'
            )
            license_checks.run(exe, record)
            work = fixture.create()
            execute(work, record, args.mutations)
    except (Exception, KeyboardInterrupt) as error:
        record('RUN', 'FAIL', reason(error), 0)
    finally:
        if work:
            try:
                fixture.cleanup(work)
            except Exception as error:
                record('CLEANUP', 'FAIL', reason(error) + ' ' + work.name, 0)
        REPORT.mkdir(exist_ok=True, parents=True)
        report = REPORT / (
            'E2E-' + datetime.datetime.now().strftime('%H%M%S-%f') + '.csv'
        )
        counts = collections.Counter()
        with report.open('x', encoding='utf-8-sig', newline='') as stream:
            writer = csv.writer(stream)
            writer.writerow(
                [
                    'ID',
                    '우선순위',
                    '시나리오',
                    '상태',
                    '경과 초',
                    '실측 근거 또는 보류 사유',
                ]
            )
            for key in dict.fromkeys([*cases, *results]):
                default = SKIP_REASONS.get(
                    key, '선행 실행 중단 또는 환경 미준비'
                )
                row = results.get(key, ['SKIP', '', default])
                writer.writerow([key, *cases.get(key, ['', '실행 점검']), *row])
                if key in cases:
                    counts[row[0]] += 1
        print(report.name, dict(counts))
    if any(v[0] == 'FAIL' for v in results.values()):
        return 1
    return 0 if counts['PARTIAL'] else 2


if __name__ == '__main__':
    sys.exit(main())
