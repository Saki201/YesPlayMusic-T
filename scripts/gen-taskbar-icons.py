# 生成任务栏缩略图工具栏按钮图标（src-tauri/icons/taskbar/*.ico）
#
# 32 位 ARGB 多尺寸（16/20/24/32，覆盖 100%~200% DPI 的 SM_CXSMICON），
# 白色实心图形 + 半透明深色描边——深色/浅色任务栏弹层都可辨。
# 仅用标准库，重跑即可重新生成。
import struct
from pathlib import Path

SIZES = [16, 20, 24, 32]
SS = 4  # 每轴超采样倍数（抗锯齿）
OUT_DIR = Path(__file__).resolve().parent.parent / "src-tauri" / "icons" / "taskbar"


def in_glyph(name: str, x: float, y: float) -> bool:
    """归一化坐标 (0..1) 的形状判定"""
    m = 0.18  # 上下边距
    if name == "play":  # 右指三角
        x0, x1 = 0.26, 0.88
        if not (x0 <= x <= x1):
            return False
        t = (x - x0) / (x1 - x0)
        return abs(y - 0.5) <= (1 - m * 2) / 2 * (1 - t)
    if name == "pause":  # 双竖条
        return m <= y <= 1 - m and (0.24 <= x <= 0.44 or 0.56 <= x <= 0.76)
    if name == "prev":  # 左竖条 + 左指三角
        if 0.16 <= x <= 0.30 and m <= y <= 1 - m:
            return True
        x0, x1 = 0.38, 0.88
        if not (x0 <= x <= x1):
            return False
        t = (x - x0) / (x1 - x0)
        return abs(y - 0.5) <= (1 - m * 2) / 2 * t
    if name == "next":  # 右指三角 + 右竖条
        if 0.70 <= x <= 0.84 and m <= y <= 1 - m:
            return True
        x0, x1 = 0.12, 0.62
        if not (x0 <= x <= x1):
            return False
        t = (x - x0) / (x1 - x0)
        return abs(y - 0.5) <= (1 - m * 2) / 2 * (1 - t)
    raise ValueError(name)


def coverage(name: str, size: int):
    """超采样计算每像素覆盖率"""
    n = size * SS
    cov = [[0.0] * size for _ in range(size)]
    for py in range(size):
        for px in range(size):
            hit = 0
            for sy in range(SS):
                for sx in range(SS):
                    x = (px * SS + sx + 0.5) / n
                    y = (py * SS + sy + 0.5) / n
                    if in_glyph(name, x, y):
                        hit += 1
            cov[py][px] = hit / (SS * SS)
    return cov


def render_bgra(name: str, size: int) -> bytes:
    """白色图形 + 1px 深色柔边，输出 top-down BGRA"""
    cov = coverage(name, size)
    rows = []
    for y in range(size):
        row = bytearray()
        for x in range(size):
            a_g = cov[y][x]
            a_dilate = max(
                cov[ny][nx]
                for ny in range(max(0, y - 1), min(size, y + 2))
                for nx in range(max(0, x - 1), min(size, x + 2))
            )
            outline = max(0.0, a_dilate - a_g) * 0.5  # 黑色描边强度
            alpha = a_g + outline * (1 - a_g)
            if alpha <= 0:
                row += b"\x00\x00\x00\x00"
            else:
                c = round(255 * a_g / alpha)  # 白色成分占比
                a = round(255 * alpha)
                row += bytes((c, c, c, a))
        rows.append(bytes(row))
    return b"".join(rows)


def ico_image(size: int, bgra_topdown: bytes) -> bytes:
    """BITMAPINFOHEADER + 自底向上像素 + 全零 AND 掩码"""
    header = struct.pack(
        "<IiiHHIIiiII",
        40, size, size * 2, 1, 32, 0, size * size * 4, 0, 0, 0, 0,
    )
    stride = size * 4
    rows = [bgra_topdown[y * stride : (y + 1) * stride] for y in range(size)]
    pixels = b"".join(reversed(rows))  # ICO 像素自底向上
    mask_stride = ((size + 31) // 32) * 4
    mask = b"\x00" * (mask_stride * size)
    return header + pixels + mask


def write_ico(name: str):
    images = [ico_image(s, render_bgra(name, s)) for s in SIZES]
    count = len(SIZES)
    offset = 6 + 16 * count
    entries = b""
    for s, img in zip(SIZES, images):
        entries += struct.pack(
            "<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(img), offset
        )
        offset += len(img)
    data = struct.pack("<HHH", 0, 1, count) + entries + b"".join(images)
    out = OUT_DIR / f"{name}.ico"
    out.write_bytes(data)
    print(f"{out} ({len(data)} bytes)")


if __name__ == "__main__":
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    for glyph in ("prev", "play", "pause", "next"):
        write_ico(glyph)
