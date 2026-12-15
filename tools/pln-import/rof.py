"""Experimental read-only reader for the observed Archicad 27 ROF layout.
Format notes: https://www.innerscene.com/tools/pln-file-format
QuickLZ level 1 format: https://github.com/ReSpeak/quicklz/blob/master/Format.md
Independent implementation. All other field offsets inferred from the sample.
No code from the authoring application. Use only on trusted, local copies.
"""

import struct


def check(ok, msg):
    if not ok:
        raise ValueError(msg)


def num(data, off, size=4):
    check(0 <= off <= len(data) - size, "truncated number")
    return int.from_bytes(data[off : off + size], "little")


def qlz(src, limit):
    flag = src[0]
    width = 4 if flag & 2 else 1
    packed = num(src, 1, width)
    size = num(src, 1 + width, width)
    pos = 1 + 2 * width
    check(flag & 0xFC == 0x44 and pos <= packed <= len(src) and 0 < size <= limit, "QuickLZ header")
    if not flag & 1:
        check(packed == size + pos, "QuickLZ literal")
        return src[pos:packed], packed
    out = bytearray()
    last = [-1] * 4096
    cursor = 0
    control = 1
    while len(out) < size:
        if control == 1:
            control = num(src, pos)
            check(control >> 31, "QuickLZ control")
            pos += 4
        start = len(out)
        match = control & 1
        control >>= 1
        if match:
            token = num(src, pos, 2)
            pos += 2
            count = (token & 15) + 2
            if count == 2:
                count = src[pos]
                pos += 1
            base = last[token >> 4]
            check(base >= 0 and 3 <= count <= size - start, "QuickLZ reference")
            span = out[base : base + count]
            out.extend((span * ((count + len(span) - 1) // len(span)))[:count])
        else:
            out.append(src[pos])
            pos += 1
        stop = start + 1 if match else start - 1
        while cursor < stop:
            w = out[cursor] | (out[cursor + 1] << 8) | (out[cursor + 2] << 16)
            last[(w ^ (w >> 12)) & 4095] = cursor
            cursor += 1
        if match:
            cursor = len(out)
    check(pos == packed, ("QuickLZ consumed", pos, packed))
    return bytes(out), packed


def group(x):
    check(x.startswith(bytes.fromhex("79a8a99645b44af3983833c33a061b06")), "group header")
    size, count = struct.unpack_from("<QQ", x, 16)
    check(0 < size <= 64 << 20 and 0 < count <= 256, "group size")
    pos = 32
    out = bytearray()
    for _ in range(count):
        n = num(x, pos)
        pos += 4
        chunk, used = qlz(x[pos : pos + n], min(1 << 20, size - len(out)))
        check(used == n, "group chunk")
        out.extend(chunk)
        pos += n
    check(len(out) == size and pos + 2 + num(x, pos, 2) == len(x), "group trailer")
    return bytes(out)


def directory(b):
    check(b.startswith(b"ROF FDB ") and b[32:34] == b"BL" and num(b, 38, 2) == 65000, "expected ROF FDB root")
    base = 32 + 16 * num(b, 63)
    check(32 < base < len(b), "root extent")
    roots = []
    classes = []
    pos = 32
    while pos < base:
        check(b[pos : pos + 2] == b"BL", "root block")
        extent = 16 * num(b, pos + 2)
        check(0 < extent <= base - pos, "root block length")
        if num(b, pos + 6, 2) == 65001:
            classes.append(b[pos + 31 : pos + 31 + num(b, pos + 27)])
        if num(b, pos + 6, 2) == 65003:
            length = num(b, pos + 27)
            check(40 <= length <= extent - 31 and (length - 40) % 30 == 0, "directory size")
            roots.append(b[pos + 71 : pos + 31 + length])
        pos += extent
    check(len(roots) == 1 and len(classes) == 1, "ambiguous directory")
    yield 65001, classes[0]
    rows = []
    for tag, start, units, guid in struct.iter_unpack("<HQI16s", roots[0]):
        if not units:
            check(tag == 65502, "unsupported directory row")
            continue
        i = base + start * 16
        end = i + units * 16
        check(end <= len(b), "allocation outside file")
        if tag != 65400:
            check(
                b[i : i + 2] == b"BL"
                and num(b, i + 6, 2) == tag
                and num(b, i + 2) == units
                and b[i + 11 : i + 27] == guid,
                "allocation mismatch",
            )
        rows.append((i, end, tag))
    prev = base
    for i, end, tag in sorted(rows):
        check(i >= prev, "overlap")
        prev = end
        yield tag, b[i:end]


def records(b):
    expanded = decoded = 0
    seen = set()
    for tag, x in directory(b):
        if tag == 65001:
            classes = x
            continue
        if tag == 65400:
            expanded += num(x, 16, 8)
            check(expanded <= 256 << 20, "expansion limit")
            x = group(x)
        pos = 0
        while pos < len(x):
            n = num(x, pos + 2) * 16
            check(
                x[pos : pos + 2] == b"BL" and 0 < n <= len(x) - pos,
                ("bad BL", pos, len(x), x[pos : pos + 18].hex()),
            )
            raw = x[pos : pos + n]
            typ = num(raw, 6, 2)
            if typ != 65500:  # unused extent
                guid = raw[11:27]
                check(guid not in seen and len(guid) == 16, "object id")
                seen.add(guid)
                data = payload(raw)
                decoded += len(data)
                check(decoded < 256 << 20, "record limit")
                check(len(data) >= 16 and data[:16] == classes[typ * 16 : typ * 16 + 16], "class mismatch")
                yield guid, data
            pos += n


def payload(x):
    kind = x[10]
    width = 2 if (x[9] & 15) < 7 else 4
    length = num(x, 27, width)
    start = 27 + width
    size = length if kind == 132 else num(x, start)
    start += 4 if kind == 132 else 8
    check(size <= 64 << 20 and start + length <= len(x), "payload size")
    src = x[start : start + length]
    if kind == 132:
        return src
    out = bytearray()
    if kind == 133:
        data = iter(src)
        for mask in data:
            check(len(out) < size, "trailing mask")
            for j in range(min(8, size - len(out))):
                out.append(next(data) if mask & (1 << j) else 0)
    elif kind == 134:
        pos = 0
        while pos < length:
            chunk, n = qlz(memoryview(src)[pos:], min(1 << 18, size - len(out)))
            pos += n
            out.extend(chunk)
    else:
        raise ValueError(("encoding", kind))
    check(len(out) == size, ("size", len(out), size))
    return bytes(out)
