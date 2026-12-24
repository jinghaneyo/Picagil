"""시험 사본 안에서만 실행 파일 교체, 실패 복원, 재실행을 관찰한다."""

import hashlib
import json
import shutil
import tomllib

import win32api as api
import win32con as wc
import win32event as event
import win32gui as gui
import win32process as wp

import fixture
import license_checks
from scenarios import box, button, changed, read
from windows_ui import App, children, require, wait


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def setting(a, index, code=None):
    a.menu(120, 540)
    h = a.dialog('단축키')
    field = children(h)[1100 + index]
    if code is not None:
        read(field, 0x401, code)
    value = read(field, 0x402)
    button(a, h, 1 if code is not None else 2)
    wait(lambda: not gui.IsWindow(h), '설정 창 닫기 실패')
    return value


def prompt(a, message):
    a.menu(40, 540)
    h = a.dialog('업데이트')
    controls = children(h)
    wait(
        lambda: (
            message in gui.GetWindowText(controls[1320])
            and bool(gui.IsWindowEnabled(controls[1])) == (message == 'v9.10.0')
        ),
        '업데이트 창 상태 불일치',
    )
    return h


def close(a, h):
    button(a, h, 2)
    wait(lambda: not gui.IsWindow(h), '창 닫기 실패')


def check_restarted_process(previous, folder):
    def replacement():
        pids = []

        def collect(h, _):
            if (
                gui.IsWindowVisible(h)
                and gui.GetClassName(h) == 'PicagilOverlay'
            ):
                pid = wp.GetWindowThreadProcessId(h)[1]
                if pid != previous.pid:
                    pids.append(pid)

        gui.EnumWindows(collect, None)
        return pids[0] if pids else None

    pid = wait(replacement, '예 선택 후 새 편집 창 없음', 12)
    proc = api.OpenProcess(
        wc.SYNCHRONIZE | wc.PROCESS_QUERY_INFORMATION | wc.PROCESS_TERMINATE,
        False,
        pid,
    )
    try:
        new = App(proc, pid, folder).overlay()
        require(setting(new, 7) == 119, '자동 재시작 후 설정 유실')
        h = prompt(new, '최신 버전')
        require(
            'v9.10.0' in gui.GetWindowText(children(h)[1330]),
            '자동 재시작 버전 불일치',
        )
        close(new, h)
        new.select()
        require(changed(new.finish()) == 0, '자동 재시작 후 이전 마킹 잔존')
    finally:
        if event.WaitForSingleObject(proc, 0) == wc.WAIT_TIMEOUT:
            api.TerminateProcess(proc, 1)
            require(
                event.WaitForSingleObject(proc, 5000) == 0,
                '재시작 프로세스 종료 실패',
            )
        proc.Close()


def replay(desktop, exe, key, folder):
    with desktop.launch(exe, folder) as a:
        a.overlay()
        if key == 'BOOT-10':
            box(a)
            a.send(a.h, wc.WM_DISPLAYCHANGE, 32, 0)
            alert = a.dialog('Picagil')
            wait(
                lambda: any(
                    '모니터 구성이 변경' in gui.GetWindowText(child)
                    for child in children(alert).values()
                ),
                '모니터 변경 안내 없음',
            )
            a.send(alert, wc.WM_CLOSE)
            require(
                event.WaitForSingleObject(a.proc, 6000) == 0
                and wp.GetExitCodeProcess(a.proc) == 1,
                '오류 종료 실패',
            )
            require(not a.output.exists(), '잘못된 복사')
        elif key == 'FLOW-06':
            setting(a, 7, 119)
            box(a)
            a.select()
            close(a, prompt(a, '확인 필요'))
            a.key(119)
            a.exit()
            require(changed(a.image()) > 100, '업데이트 실패 후 마킹 누락')
            require((folder / 'attempts').read_bytes() == b'x', 'F8 중복 실행')
        else:
            setting(a, 3, 118)
            a.key(118)
            a.drag(150, 100, 330, 190)
            a.mouse(wc.WM_MOUSEWHEEL, 100, 60, 120 << 16)
            a.menu(50, 200)
            a.drag(200, 180, 420, 300)
            edit = wait(
                lambda: gui.FindWindowEx(a.h, 0, 'Edit', None), '입력창 없음'
            )
            a.send(edit, wc.WM_CHAR, ord('가'))
            a.send(a.h, wc.WM_SYSKEYDOWN, wc.VK_F4, 1 << 29)
            a.exit()
            require(not a.output.exists(), '종료 중 자동 복사')
    with desktop.launch(exe, folder) as a:
        a.overlay()
        if key == 'FLOW-06':
            require(setting(a, 7) == 119, '재실행 후 F8 설정 소실')
            return '오프라인 오류 후 F8로 한 번만 복사, 재실행 후 설정 유지'
        if key == 'FLOW-07':
            require(setting(a, 3) == 118, '재실행 후 F7 설정 소실')
            a.menu(40, 360)
        a.select()
        require(changed(a.finish()) == 0, '재실행 후 편집 잔존')
        return '다시 시작해 이전 편집 없는 301×177 이미지 출력'


def upgrade(desktop, exe, key, folder):
    # 공유 빌드 결과와 별도의 경로에서만 교체한다.
    work = folder.parent
    require(
        work.resolve().parent == fixture.TEMP
        and (work / 'PICAGIL-E2E.marker').read_text() == work.name,
        '시험 경로 불일치',
    )
    binary = folder / 'Picagil.exe'
    shutil.copyfile(exe, binary)
    old_hash = digest(binary)
    target = work / 'next.exe'
    new_hash = digest(target)
    asset = target.read_bytes()
    current = tomllib.loads((work / 'Cargo.toml').read_text(encoding='utf8'))[
        'package'
    ]['version']
    assets = [
        dict(name='LICENSE', id=7, state='uploaded', size=1067),
        dict(
            name='Picagil.exe',
            id=42,
            size=len(asset),
            state='uploaded',
            digest='sha256:' + new_hash,
        ),
    ]
    meta = dict(
        tag_name='v9.10.0', draft=False, prerelease=False, assets=assets
    )
    (folder / 'latest').write_bytes(b'200' + json.dumps(meta).encode())
    (folder / 'asset').write_bytes(b'200' + asset)
    prior = folder / 'Picagil.exe.update-existing.bak'
    prior.write_bytes(b'old')
    evidence = folder / '보관 자료.txt'
    evidence.write_bytes(b'keep')
    fail = {
        'UPD-10': 'slow',
        'UPD-14': 'deny-stage',
        'UPD-16': 'deny-move',
    }.get(key)
    if fail:
        (folder / fail).touch()
    if key == 'UPD-11':
        (folder / 'asset').write_bytes(b'200' + asset[:8192])
    with desktop.launch(binary, folder) as a:
        a.overlay()
        setting(a, 7, 119)
        box(a)
        a.select()
        h = prompt(a, 'v9.10.0')
        if key == 'LIC-04':
            license_checks.check_binary(target, work)
            require(
                (work / 'LICENSE').read_bytes()
                == (fixture.ROOT / 'LICENSE').read_bytes(),
                '시험 배포 원문 불일치',
            )
        if key == 'UPD-10':
            button(a, h, 1)
            wait(
                lambda: '다운로드 중' in gui.GetWindowText(children(h)[1320]),
                '전송 시작 누락',
            )
            close(a, h)
            (folder / 'slow').unlink()
            close(a, prompt(a, 'v9.10.0'))
            require(changed(a.finish()) > 100, '취소 후 마킹 소실')
            require(
                digest(binary) == old_hash and not list(folder.glob('*.tmp')),
                '취소 후 변경',
            )
            return '전송 중 취소, 재조회, 원본 해시와 작업 유지'
        errors = {
            'UPD-11': 'SHA-256',
            'UPD-14': '쓰기 거부',
            'UPD-16': '복원했습니다',
        }
        if key in errors:
            button(a, h, 1)
            wait(
                lambda: errors[key] in gui.GetWindowText(children(h)[1330]),
                '실패 안내 누락 ' + errors[key],
            )
            close(a, h)
            require(
                digest(binary) == old_hash and not list(folder.glob('*.tmp')),
                '원본 복구 실패',
            )
            if fail:
                (folder / fail).unlink()
            (folder / 'asset').write_bytes(b'200' + asset)
            if key != 'UPD-16':
                h = prompt(a, 'v9.10.0')
        if key != 'UPD-16':
            button(a, h, 1)
            complete = wait(
                lambda: a.find('#32770', '업데이트 완료'),
                '완료 확인 창 없음',
                12,
            )
            require(
                any(
                    'v9.10.0' in gui.GetWindowText(control)
                    and '재시작하시겠습니까?' in gui.GetWindowText(control)
                    for control in children(complete).values()
                ),
                '완료 및 재시작 안내 누락',
            )
            button(a, complete, wc.IDYES if key == 'UPD-15' else wc.IDNO)
            wait(lambda: not gui.IsWindow(complete), '완료 확인 창 닫기 실패')
        if key == 'UPD-15':
            a.exit()
            check_restarted_process(a, folder)
        else:
            a.key(119)
            a.exit()
            require(changed(a.image()) > 100, '교체 후 기존 작업 소실')
    require(
        prior.read_bytes() == b'old' and evidence.read_bytes() == b'keep',
        '기존 파일 변경',
    )
    require(not list(folder.glob('*.tmp')), '임시 파일 잔존')
    backups = [p for p in folder.glob('*.bak') if p != prior]
    if key == 'UPD-16':
        require(not backups and digest(binary) == old_hash, '백업 복원 실패')
    else:
        require(
            digest(binary) == new_hash
            and len(backups) == 1
            and digest(backups[0]) == old_hash,
            '새 파일·백업 검증 실패',
        )
    if key == 'UPD-15':
        return '완료 확인에서 예 선택 후 새 프로세스 v9.10.0 시작, F8 설정·백업 보존'
    with desktop.launch(binary, folder) as a:
        a.overlay()
        require(setting(a, 7) == 119, '설정 유실')
        h = prompt(a, 'v9.10.0' if key == 'UPD-16' else '최신 버전')
        expected = current if key == 'UPD-16' else '9.10.0'
        wait(
            lambda: (
                'v' + expected
                in gui.GetWindowText(
                    children(h)[1320 if key == 'UPD-16' else 1330]
                )
            ),
            '재시작 버전 불일치',
        )
        close(a, h)
    if key == 'UPD-17':
        restore = folder / 'old.exe'
        shutil.copyfile(backups[0], restore)
        with desktop.launch(restore, folder) as a:
            a.overlay()
            close(a, prompt(a, 'v9.10.0'))
    return f'격리 사본 재실행 v{expected}, 이전 자료·F8 보존, 해시 검증'


CASES = {k: replay for k in ['BOOT-10', 'FLOW-06', 'FLOW-07']}
CASES.update(
    {
        k: upgrade
        for k in [
            'UPD-10',
            'UPD-11',
            'UPD-14',
            'UPD-15',
            'UPD-16',
            'UPD-17',
            'LIC-04',
        ]
    }
)
