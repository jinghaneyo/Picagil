"""비활성 데스크톱에서 해당 프로세스의 창에만 메시지를 보낸다."""

import ctypes
import time
import uuid
from contextlib import contextmanager

import win32api as api
import win32con as wc
import win32event as event
import win32gui as gui
import win32process as wp
import win32service as ws
from PIL import Image


def wait(test, reason, seconds=6):
    limit = time.monotonic() + seconds
    while time.monotonic() < limit:
        value = test()
        if value:
            return value
        time.sleep(0.025)
    raise AssertionError(reason)


def require(ok, reason):
    if not ok:
        raise AssertionError(reason)


def children(h):
    items = {}
    gui.EnumChildWindows(
        h, lambda a, _: items.update({gui.GetDlgCtrlID(a): a}), None
    )
    return items


class Desktop:
    def __init__(self):
        ctypes.windll.user32.SetProcessDpiAwarenessContext(-4)
        self.name = 'PicagilTest' + uuid.uuid4().hex
        self.desktop = ws.CreateDesktop(self.name, 0, 0x1FF, None)
        self.desktop.SetThreadDesktop()

    @contextmanager
    def launch(self, exe, folder):
        si = wp.STARTUPINFO()
        si.lpDesktop = self.name
        proc, thread, pid, tid = wp.CreateProcess(
            str(exe), None, None, None, False, 0, None, str(folder), si
        )
        try:
            yield App(proc, pid, folder)
        finally:
            if event.WaitForSingleObject(proc, 0) == wc.WAIT_TIMEOUT:
                api.TerminateProcess(proc, 1)
                require(event.WaitForSingleObject(proc, 5000) == 0, '종료 실패')
            thread.Close()
            proc.Close()


class App:
    def __init__(self, proc, pid, folder):
        self.proc, self.pid = proc, pid
        self.output = folder / 'output.dib'

    def find(self, cls, title=''):
        result = []

        def match(h, _):
            if (
                wp.GetWindowThreadProcessId(h)[1] == self.pid
                and gui.IsWindowVisible(h)
                and gui.GetClassName(h) == cls
                and title in gui.GetWindowText(h)
            ):
                result.append(h)

        try:
            api.SetLastError(0)
            gui.EnumWindows(match, None)
        except gui.error as error:
            if error.winerror not in (2, 87, 1400):
                raise
        return result[0] if result else None

    def dialog(self, title):
        return wait(lambda: self.find('#32770', title), title + ' 창 없음')

    def overlay(self):
        self.h = wait(lambda: self.find('PicagilOverlay'), '편집 창 없음')
        _, _, w, h = gui.GetClientRect(self.h)
        self.scale = min(
            ctypes.windll.user32.GetDpiForWindow(self.h) / 96, h / 614, w / 216
        )
        self.x = round(w - 200 * self.scale)
        self.y = round((h - 590 * self.scale) / 2)
        return self

    def send(self, h, message, wpval=0, lp=0):
        require(
            wp.GetWindowThreadProcessId(h)[1] == self.pid, '다른 프로세스 창'
        )
        gui.PostMessage(h, message, wpval, lp)

    def key(self, key):
        self.send(self.h, wc.WM_KEYDOWN, key)
        self.send(self.h, wc.WM_KEYUP, key)

    def mouse(self, message, x, y, flags=0):
        self.send(self.h, message, flags, api.MAKELONG(x, y))

    def drag(self, x, y, a, b, cancel=False):
        self.mouse(wc.WM_LBUTTONDOWN, x, y, 1)
        self.mouse(wc.WM_MOUSEMOVE, a, b, 1)
        if cancel:
            self.key(27)
        self.mouse(wc.WM_LBUTTONUP, a, b)

    def menu(self, x, y):
        a = self.x + round(x * self.scale)
        b = self.y + round((y + 28) * self.scale)
        self.drag(a, b, a, b)

    def select(self):
        self.key(ord('S'))
        self.drag(100, 60, 400, 236)

    def exit(self):
        require(
            event.WaitForSingleObject(self.proc, 6000) == 0,
            '프로세스 종료 지연',
        )
        require(wp.GetExitCodeProcess(self.proc) == 0, '비정상 종료')

    def image(self, size=(301, 177)):
        def load():
            # 파일이 생긴 직후에는 잠시 열리지 않을 수 있다.
            try:
                return Image.open(self.output)
            except (FileNotFoundError, PermissionError):
                return None

        with wait(load, 'DIB 출력 없음') as im:
            require(im.size == size, f'출력 크기 불일치 {im.size}')
            rgb = im.convert('RGB')
        if size == (301, 177):
            for pt, color in [
                ((11, 11), (22, 100, 216)),
                ((290, 11), (255, 159, 28)),
                ((11, 166), (16, 148, 107)),
                ((290, 166), (153, 70, 204)),
            ]:
                require(rgb.getpixel(pt) == color, f'모서리 색 불일치 {pt}')
        return rgb

    def finish(self, size=(301, 177)):
        self.key(13)
        self.exit()
        return self.image(size)
