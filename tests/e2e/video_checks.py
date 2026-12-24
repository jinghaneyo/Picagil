"""로컬 합성 시험 영상의 형식과 전체 디코딩을 검사한다."""

import json
import math
from fractions import Fraction
from pathlib import Path
import subprocess


def inspect_video(path, width, height, seconds, audio):
    """MP4/H.264와 선택적 AAC 트랙을 검사하고 한국어 판정 근거를 반환한다.

    width와 height는 패딩을 포함한 출력 해상도이며 audio는 트랙 존재 여부다.
    프레임률은 측정값만 기록한다. 화면 내용·주파수·AV 동기는 검사하지 않는다.
    ffprobe는 30초, 전체 디코딩은 300초 이내에 완료되어야 한다.
    """
    if any(type(value) is not int or value <= 0 for value in (width, height)):
        raise AssertionError('기대 해상도는 양의 정수여야 합니다.')
    if (
        type(seconds) not in (int, float)
        or not math.isfinite(seconds)
        or seconds <= 0
    ):
        raise AssertionError('기대 지속시간은 유한한 양수여야 합니다.')
    if type(audio) is not bool:
        raise AssertionError('오디오 기대값은 bool이어야 합니다.')

    try:
        source = Path(path)
        if str(source).startswith(('\\\\', '//')):
            raise AssertionError('네트워크 경로는 검사할 수 없습니다.')
        source = source.resolve(strict=True)
        if str(source).startswith(('\\\\', '//')) or not source.is_file():
            raise AssertionError('로컬 일반 파일만 검사할 수 있습니다.')
    except (OSError, TypeError, ValueError, RuntimeError):
        raise AssertionError('검사할 로컬 파일을 열 수 없습니다.') from None
    if source.suffix.lower() != '.mp4':
        raise AssertionError('검사 파일의 확장자는 .mp4여야 합니다.')

    def run(tool, arguments, timeout, capture=False):
        try:
            result = subprocess.run(
                [tool, '-hide_banner', '-v', 'error', *arguments],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE if capture else subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                timeout=timeout,
                check=False,
            )
        except subprocess.TimeoutExpired:
            raise AssertionError(
                f'{tool} 검사가 {timeout}초 제한을 초과했습니다.'
            ) from None
        except OSError:
            raise AssertionError(
                f'{tool} 실행 파일을 사용할 수 없습니다.'
            ) from None
        if result.returncode != 0:
            raise AssertionError(
                f'{tool} 검사에 실패했습니다. 파일 손상 또는 형식을 확인하세요.'
            )
        return result.stdout

    raw = run(
        'ffprobe',
        [
            '-protocol_whitelist',
            'file',
            '-show_entries',
            'format=format_name,duration:format_tags=major_brand,compatible_brands:'
            'stream=codec_type,codec_name,width,height,r_frame_rate,avg_frame_rate,'
            'duration,sample_rate,channels,channel_layout',
            '-of',
            'json',
            str(source),
        ],
        30,
        capture=True,
    )
    try:
        metadata = json.loads(raw)
    except (ValueError, UnicodeError):
        raise AssertionError(
            'ffprobe 결과를 JSON으로 해석할 수 없습니다.'
        ) from None
    if not isinstance(metadata, dict):
        raise AssertionError('ffprobe 메타데이터가 올바른 객체가 아닙니다.')
    container = metadata.get('format', {})
    streams = metadata.get('streams', [])
    if (
        not isinstance(container, dict)
        or not isinstance(streams, list)
        or any(not isinstance(stream, dict) for stream in streams)
    ):
        raise AssertionError(
            '컨테이너 또는 트랙 메타데이터가 올바르지 않습니다.'
        )

    # ffprobe는 MOV와 MP4를 같은 디먹서 이름으로 보고하므로 브랜드도 확인한다.
    tags = container.get('tags', {})
    if not isinstance(tags, dict):
        raise AssertionError('MP4 브랜드 메타데이터가 올바르지 않습니다.')
    brand = tags.get('major_brand', '').strip()
    compatible = tags.get('compatible_brands', '')
    mp4_brands = {
        'isom',
        'iso2',
        'iso3',
        'iso4',
        'iso5',
        'iso6',
        'iso7',
        'iso8',
        'iso9',
        'mp41',
        'mp42',
        'avc1',
        'dash',
        'MSNV',
    }
    brands = {
        compatible[index : index + 4] for index in range(0, len(compatible), 4)
    }
    if (
        'mp4' not in container.get('format_name', '').split(',')
        or brand == 'qt'
        or not ({brand} | brands) & mp4_brands
    ):
        raise AssertionError('실제 컨테이너가 MP4가 아닙니다.')

    videos = [
        stream for stream in streams if stream.get('codec_type') == 'video'
    ]
    audios = [
        stream for stream in streams if stream.get('codec_type') == 'audio'
    ]
    if (
        len(videos) != 1
        or len(audios) != int(audio)
        or len(streams) != 1 + int(audio)
    ):
        raise AssertionError(
            '비디오 1개와 지정한 오디오 수 외의 트랙이 있습니다.'
        )
    video = videos[0]
    if video.get('codec_name') != 'h264':
        raise AssertionError('비디오 코덱이 H.264가 아닙니다.')
    if video.get('width') != width or video.get('height') != height:
        raise AssertionError(
            f'영상 해상도가 기대값 {width}×{height}와 다릅니다.'
        )
    if audio:
        track = audios[0]
        if (
            track.get('codec_name') != 'aac'
            or track.get('sample_rate') != '48000'
            or track.get('channels') != 2
            or track.get('channel_layout') != 'stereo'
        ):
            raise AssertionError('오디오가 AAC 스테레오 48kHz 형식이 아닙니다.')

    durations = []
    for label, entry in [
        ('컨테이너', container),
        ('비디오', video),
        *([('오디오', audios[0])] if audio else []),
    ]:
        try:
            duration = float(entry['duration'])
        except (KeyError, TypeError, ValueError, OverflowError):
            raise AssertionError(
                f'{label} 지속시간을 확인할 수 없습니다.'
            ) from None
        if (
            not math.isfinite(duration)
            or duration <= 0
            or abs(duration - seconds) > 1
        ):
            raise AssertionError(
                f'{label} 지속시간이 기대값 {seconds}초의 ±1초 범위를 벗어났습니다.'
            )
        durations.append(f'{label} {duration:.3f}초')

    rates = []
    for key, label in [('r_frame_rate', '기준'), ('avg_frame_rate', '평균')]:
        try:
            rate = Fraction(video[key])
            if rate <= 0:
                raise ValueError
            rates.append(f'{label} {rate}fps')
        except (KeyError, TypeError, ValueError, ZeroDivisionError):
            raise AssertionError(
                f'{label} 프레임률을 확인할 수 없습니다.'
            ) from None

    run(
        'ffmpeg',
        [
            '-nostdin',
            '-xerror',
            '-err_detect',
            'explode',
            '-protocol_whitelist',
            'file',
            '-i',
            str(source),
            '-map',
            '0:v:0',
            *(['-map', '0:a:0'] if audio else []),
            '-f',
            'null',
            '-',
        ],
        300,
    )
    audio_evidence = 'AAC 스테레오 48kHz 오디오 1개' if audio else '오디오 없음'
    return (
        f'MP4, H.264 비디오 1개 {width}×{height}, {audio_evidence}; '
        f'{", ".join(durations)} (기대값 {seconds}초 ±1초); '
        f'{", ".join(rates)} (목표 30fps, 측정값 기록); 전체 디코딩 통과.'
    )
