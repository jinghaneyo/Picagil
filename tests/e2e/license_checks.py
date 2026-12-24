"""소스 라이선스와 실제 배포 실행 파일의 리소스를 대조한다."""

import ctypes
from ctypes import wintypes
import hashlib
import json
import os
import pathlib
import re
import shutil
import struct
import subprocess
import time


_ROOT = pathlib.Path(__file__).resolve().parents[2]
_MIT_TERMS = """Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""


class _Unavailable(Exception):
    pass


def _source():
    if not shutil.which('cargo'):
        raise _Unavailable('Cargo가 없어 오프라인 메타데이터를 조회할 수 없음')
    license_path = _ROOT / 'LICENSE'
    for document in (_ROOT / 'docs/Readme.md', _ROOT / 'tests/e2e/release.md'):
        links = re.findall(
            r'\[[^\]]+\]\(([^)]+)\)', document.read_text(encoding='utf-8')
        )
        if not any(
            (document.parent / link).resolve() == license_path for link in links
        ):
            raise ValueError(
                f'{document.relative_to(_ROOT)}에 루트 LICENSE 링크가 없음'
            )
    text = license_path.read_text(encoding='utf-8')
    header = re.match(
        r'\s*MIT License\s+Copyright \(c\) (\d{4}) ([^\r\n]+)\s+', text
    )
    if not header or header.group(1, 2) != ('2026', 'jinghaneyo'):
        raise ValueError(
            'MIT 제목 또는 저작권 연도·권리자가 기대값 2026 jinghaneyo와 다름'
        )
    if text[header.end() :].split() != _MIT_TERMS.split():
        raise ValueError('LICENSE의 허가·고지·보증 부인 전문이 MIT 원문과 다름')
    result = subprocess.run(
        [
            'cargo',
            'metadata',
            '--locked',
            '--offline',
            '--no-deps',
            '--format-version',
            '1',
        ],
        cwd=_ROOT,
        capture_output=True,
        text=True,
        encoding='utf-8',
        errors='replace',
        timeout=30,
        creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0),
    )
    if result.returncode:
        raise ValueError(
            f'cargo metadata --locked --offline 실패(종료 코드 {result.returncode})'
        )
    metadata = json.loads(result.stdout)
    packages = [
        p
        for p in metadata['packages']
        if p['name'] == 'picagil'
        and pathlib.Path(p['manifest_path']).resolve() == _ROOT / 'Cargo.toml'
    ]
    if len(packages) != 1 or packages[0]['license'] != 'MIT':
        raise ValueError('루트 picagil 패키지의 license가 MIT가 아님')
    return '문서 2개 링크 → 루트 MIT 전문(2026 jinghaneyo) → 오프라인 Cargo license=MIT 일치'


def check_binary(exe, source=_ROOT):
    if os.name != 'nt' or struct.calcsize('P') != 8:
        raise _Unavailable('Windows x64 Python 환경이 필요함')
    if not exe.is_file():
        raise _Unavailable('검증할 실행 파일이 없음')
    with exe.open('rb') as stream:
        if stream.read(2) != b'MZ':
            raise ValueError('실행 파일에 MZ 헤더가 없음')
        stream.seek(0x3C)
        pe_offset = struct.unpack('<I', stream.read(4))[0]
        stream.seek(pe_offset)
        if stream.read(6) != b'PE\0\0\x64\x86':
            raise ValueError('Windows x64 PE 실행 파일이 아님')

    version = ctypes.WinDLL('version', use_last_error=True)
    version.GetFileVersionInfoSizeW.argtypes = [
        wintypes.LPCWSTR,
        ctypes.POINTER(wintypes.DWORD),
    ]
    version.GetFileVersionInfoSizeW.restype = wintypes.DWORD
    version.GetFileVersionInfoW.argtypes = [
        wintypes.LPCWSTR,
        wintypes.DWORD,
        wintypes.DWORD,
        ctypes.c_void_p,
    ]
    version.GetFileVersionInfoW.restype = wintypes.BOOL
    version.VerQueryValueW.argtypes = [
        ctypes.c_void_p,
        wintypes.LPCWSTR,
        ctypes.POINTER(ctypes.c_void_p),
        ctypes.POINTER(wintypes.UINT),
    ]
    version.VerQueryValueW.restype = wintypes.BOOL
    unused = wintypes.DWORD()
    size = version.GetFileVersionInfoSizeW(str(exe), ctypes.byref(unused))
    if not size:
        raise ctypes.WinError(ctypes.get_last_error())
    data = ctypes.create_string_buffer(size)
    if not version.GetFileVersionInfoW(str(exe), 0, size, data):
        raise ctypes.WinError(ctypes.get_last_error())
    pointer, length = ctypes.c_void_p(), wintypes.UINT()
    if not version.VerQueryValueW(
        data,
        '\\VarFileInfo\\Translation',
        ctypes.byref(pointer),
        ctypes.byref(length),
    ):
        raise ValueError('파일 속성 언어 정보가 없음')
    translations = ctypes.string_at(pointer, length.value)
    if not translations or len(translations) % 4:
        raise ValueError('파일 속성 언어 정보 크기가 잘못됨')
    copyrights = []
    for language, codepage in struct.iter_unpack('<HH', translations):
        key = f'\\StringFileInfo\\{language:04x}{codepage:04x}\\LegalCopyright'
        if (
            version.VerQueryValueW(
                data, key, ctypes.byref(pointer), ctypes.byref(length)
            )
            and length.value
        ):
            copyrights.append(
                ctypes.wstring_at(pointer, length.value).rstrip('\0')
            )
    if not copyrights or not all(
        '2026 jinghaneyo' in value and 'MIT' in value for value in copyrights
    ):
        raise ValueError('파일 속성 저작권에 2026 jinghaneyo와 MIT 표기가 없음')

    kernel = ctypes.WinDLL('kernel32', use_last_error=True)
    kernel.LoadLibraryExW.argtypes = [
        wintypes.LPCWSTR,
        wintypes.HANDLE,
        wintypes.DWORD,
    ]
    kernel.LoadLibraryExW.restype = wintypes.HMODULE
    kernel.FindResourceW.argtypes = [
        wintypes.HMODULE,
        ctypes.c_void_p,
        ctypes.c_void_p,
    ]
    kernel.FindResourceW.restype = ctypes.c_void_p
    kernel.SizeofResource.argtypes = [wintypes.HMODULE, ctypes.c_void_p]
    kernel.SizeofResource.restype = wintypes.DWORD
    kernel.LoadResource.argtypes = [wintypes.HMODULE, ctypes.c_void_p]
    kernel.LoadResource.restype = ctypes.c_void_p
    kernel.LockResource.argtypes = [ctypes.c_void_p]
    kernel.LockResource.restype = ctypes.c_void_p
    kernel.FreeLibrary.argtypes = [wintypes.HMODULE]
    kernel.FreeLibrary.restype = wintypes.BOOL
    # 데이터 전용 매핑으로 실행 파일의 진입점을 호출하지 않는다.
    module = kernel.LoadLibraryExW(str(exe), None, 0x00000002 | 0x00000020)
    if not module:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        resource = kernel.FindResourceW(module, 201, 10)
        if not resource:
            raise ctypes.WinError(ctypes.get_last_error())
        size = kernel.SizeofResource(module, resource)
        handle = kernel.LoadResource(module, resource)
        pointer = kernel.LockResource(handle) if handle else None
        if not size or not pointer:
            raise ValueError('RCDATA 201 원시 바이트를 읽지 못함')
        embedded = ctypes.string_at(pointer, size)
    finally:
        if not kernel.FreeLibrary(module):
            raise ctypes.WinError(ctypes.get_last_error())
    original = (source / 'LICENSE').read_bytes()
    expected = hashlib.sha256(original).hexdigest()
    actual = hashlib.sha256(embedded).hexdigest()
    if embedded != original or actual != expected:
        raise ValueError(
            f'RCDATA 201과 LICENSE 불일치: 원문 SHA-256={expected}, 리소스={actual}'
        )
    return f'x64 PE 파일 속성 2026 jinghaneyo·MIT 확인; RCDATA 201={size}바이트, LICENSE SHA-256={actual} 일치'


def run(exe: pathlib.Path, record):
    """LIC-01·02의 실제 결과를 기록하며 LIC-03은 수행하지 않는다."""
    for case_id, check in (
        ('LIC-01', _source),
        ('LIC-02', lambda: check_binary(pathlib.Path(exe).resolve())),
    ):
        started = time.perf_counter()
        try:
            detail = check()
            status = 'PASS'
        except _Unavailable as error:
            status, detail = 'SKIP', str(error)
        except subprocess.TimeoutExpired:
            status, detail = (
                'FAIL',
                'Cargo 오프라인 메타데이터 조회가 제한 시간 30초를 초과함',
            )
        except Exception as error:
            status, detail = 'FAIL', f'{type(error).__name__}: {error}'
        record(case_id, status, detail, float(time.perf_counter() - started))
