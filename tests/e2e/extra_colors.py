"""글꼴 및 색 대화상자에서 확정·취소한 결과를 출력 이미지로 관찰한다."""

import win32gui as gui
import win32con as wc

from extra_text import create, close_edit, font_dialog, toolbar, edit, write
from scenarios import case, button
from windows_ui import children, require, wait


@case('FMT-03', 'FMT-06')
def colors(a, key, folder):
    red = (244, 63, 70)
    h = create(a, 'Color')
    if key == 'FMT-06':
        dialog, fields = font_dialog(a)
        gui.SendMessage(fields[0x472], wc.WM_SETTEXT, 0, '27')
        button(a, dialog, 2)
        wait(lambda: not gui.IsWindow(dialog), '글꼴 취소 실패')
    toolbar(a, 50, 258)
    toolbar(a, 120, 230)
    dialog = a.dialog('')
    fields = children(dialog)
    for field, channel in zip((706, 707, 708), (18, 52, 86)):
        gui.SendMessage(fields[field], wc.WM_SETTEXT, 0, str(channel))
    button(a, dialog, 1 if key == 'FMT-03' else 2)
    wait(lambda: not gui.IsWindow(dialog), '색상 창 종료 실패')
    close_edit(a, h)
    if key == 'FMT-06':
        a.drag(500, 470, 740, 590)
        b = edit(a)
        write(a, b, 'Color')
        close_edit(a, b)
    toolbar(a, 40, 90)
    a.drag(780, 325, 900, 420)
    a.key(ord('S'))
    a.drag(450, 250, 950, 625)
    result = a.finish((501, 376))
    require(result.getpixel((330, 100)) == red, '도형에 글자 색상 적용됨')
    first = result.crop((50, 50, 290, 170))
    expected = (18, 52, 86) if key == 'FMT-03' else (57, 134, 255)
    require(expected in first.getdata(), '확정한 글자 색상 누락')
    if key == 'FMT-06':
        second = result.crop((50, 220, 290, 340))
        require(
            first.tobytes() == second.tobytes(), '새 상자의 확정 서식 상속 실패'
        )
    return f'문자 RGB {expected}, 도형 빨강 유지, 직접 색상 대화상자 처리'
