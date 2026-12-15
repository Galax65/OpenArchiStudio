"""Read numeric project attributes only. Do not follow library or texture references."""

import hashlib
import struct

from rof import check, num


def string(v, start):
    n = num(v, start)
    check(n <= 65536 and start + 4 + 2 * n <= len(v), "UTF-16 field")
    return v[start + 4 : start + 4 + 2 * n].decode("utf-16le")


def attributes(group):
    surfaces = {}
    materials = {}
    for role, table in [("surface", surfaces), ("building", materials)]:
        for v in group(role):
            title = string(v, 55)
            start = 59 + 2 * num(v, 55)
            index = num(v, start + 2)
            check(index not in table and title.strip(), "ambiguous attribute")
            row = table[index] = dict(name=title, index=index)
            if role == "surface":
                rgb = struct.unpack_from("<3H", v, start + 37)
                alpha = num(v, start + 49, 2)
                check(alpha <= 100, "transparency")
                row.update(color="#" + "".join(f"{round(x / 257):02x}" for x in rgb), transparency=alpha)
            else:
                code = string(v, start + 37)
                surface = num(v, start + 57 + 2 * num(v, start + 37))
                row.update(code=code, surface=surface)
    return dict(surfaces=surfaces, building_materials=materials)


def apply(v, kind, link, attrs, *, legacy=False):
    offsets = {"wall": 355, "floor": 201, "roof": 189, "beam": 119, "column": 119, "morph": len(v) - 312}
    if legacy:
        offsets = {"wall": 369, "floor": 211, "column": 123}
    if kind not in offsets:
        return {}
    if kind in ("beam", "column"):
        v = link(v, "beamseg" if kind == "beam" else "colseg")
    index = num(v, offsets[kind])
    base = attrs["building_materials"][index]
    surface = base["surface"]
    if kind == "floor" and v[169 if legacy else 155]:
        surface = num(v, 170 if legacy else 158)
    if kind == "morph":
        surface = num(v, len(v) - 193)
    check(surface in attrs["surfaces"], "unresolved surface")
    return dict(building_material=index, surface=surface, base_surface=base["surface"])


def images(group, out, approved):
    # Only the standalone project image record can be opted in, never the
    # surface swatch cache or a bitmap from a linked library.
    result = []
    for v in group("photo"):
        n = num(v, 44)
        if not n:
            continue
        if not (v[48:56] == b"\x89PNG\r\n\x1a\n" and 48 + n <= len(v)):
            result.append(dict(role="unsupported"))
            continue
        data = v[48 : 48 + n]
        digest = hashlib.sha256(data).hexdigest()
        row = dict(role="unplaced", sha256=digest, bytes=n)
        if digest in approved:
            check(n <= 8 << 20, "image size")
            width, height = struct.unpack_from(">2I", data, 16)
            check(0 < width <= 4096 and 0 < height <= 4096, "image dimensions")
            file = out / f"image-{len(result) + 1}.png"
            file.write_bytes(data)
            row.update(path=file.name, role="embedded")
        result.append(row)
    return result


def emit_materials(model, emit):
    for surface in model["surfaces"].values():
        emit("material", name=surface["name"], color=surface["color"], transparency=surface["transparency"])
