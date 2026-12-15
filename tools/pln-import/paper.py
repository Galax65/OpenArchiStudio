"""Rebuild layout books with native sheet, title block and view commands."""

import re
import struct

from materials import string
from rof import check, num


def points(v, i, n):
    values = struct.unpack_from("<%dd" % (2 * n), v, i)
    check(all(abs(x) < 20 for x in values), "drawing extent")
    return [[round(x * 1000, 4), round(y * 1000, 4)] for x, y in zip(values[::2], values[1::2])]


def drawing(v, one, legacy):
    name = string(v, 101)
    if legacy:
        # Older references store scale and frame after two variable-length strings.
        i = 107 + 2 * num(v, 101)
        i += 4 + 2 * num(v, i)
        scale = struct.unpack_from("<d", v, i)[0]
        check(0.0001 <= scale <= 1, "drawing scale")
        return dict(name=name, at=points(v, i + 8, 1)[0], scale=round(1 / scale))
    view = one(v, "drawing")
    scale = struct.unpack_from("<d", view, 642)[0]
    check(0.0001 <= scale <= 1, "drawing scale")
    return dict(name=name, at=points(view, 120, 1)[0], scale=round(1 / scale))


def text(v, legacy):
    offsets = (153, 186) if legacy else (181, 214)
    start = next(
        i
        for i in (len(v) - offset for offset in offsets)
        if i >= 8
        and abs(struct.unpack_from("<d", v, i - 8)[0] - 1) < 1e-8
        and all(0 < x < 1.25 for x in struct.unpack_from("<2d", v, i))
    )
    value = string(v, 159 if legacy else 141)
    width = struct.unpack_from("<d", v, start + 16)[0]
    return dict(at=points(v, start, 1)[0], value=value, width=round(width, 3))


def paper_size(name, lines):
    # ISO paper inferred from the actual drawing extent and Russian master name.
    match = re.search(r"[AА]([0-4])\b", name)
    dims = [(841, 1189), (594, 841), (420, 594), (297, 420), (210, 297)]
    extents = [max((p[d] for line in lines for p in line), default=0) for d in (0, 1)]
    if match:
        size = dims[int(match[1])]
    else:
        size = min(dims, key=lambda pair: sum(abs(x - y) for x, y in zip(sorted(extents), pair)))
    return list(size[::-1] if extents[0] > extents[1] else size)


def layout_book(group, many, one, *, legacy=False):
    masters = []
    origin = 150 if legacy else 164
    for v in group("master"):
        name = string(v, 59)
        lines = [points(line, origin, 2) for line in many(v, "line")]
        for r in many(v, "border"):
            (x, y), (a, b) = points(r, origin, 2)
            lines.append([[x, y], [a, y], [a, b], [x, b], [x, y]])
        labels = [text(q, legacy) for q in many(v, "note")]
        masters.append(dict(name=name, size=paper_size(name, lines), lines=lines, labels=labels))
    sheets = []
    used = set()
    for v in group("layout"):
        name = string(v, 59)
        number = string(v, 65 + 2 * num(v, 59))
        master = string(one(v, "master"), 59)
        drawings = []
        for ref in many(v, "drawref"):
            try:
                drawings.append(drawing(ref, one, legacy))
            except (ValueError, struct.error):
                drawings.append(dict(issue="drawing reference"))
        # Separate layout subsets can legally restart their numbering.
        unique = number or str(len(sheets) + 1)
        suffix = 2
        while unique in used:
            unique = f"{number} ({suffix})"
            suffix += 1
        used.add(unique)
        sheets.append(dict(name=name, number=unique, source_number=number, master=master, drawings=drawings))
    return dict(
        masters=masters,
        sheets=sorted(sheets, key=lambda v: (v["number"].isdigit() and len(v["number"]) > 1, v["number"])),
    )


AUTO = {
    "LAYOUTNAME": "Sheet Name",
    "LAYOUTID": "Sheet Number",
    "DRAWINGSCALE": "Scale",
    "PROJECTNAME": "Project Name",
    "PROJECTNUMBER": "Project Number",
}


def annotations(note):
    x, y = note["at"]
    parts = note["value"].strip().split("\r")
    for j, s in enumerate(parts):
        if not s.strip():
            continue
        token = s.strip("<>")
        size = 2.2 if note["width"] < 100 else 3.2
        if s.startswith("ПРОЕКТНАЯ"):
            size = 5.0
        row = dict(
            at=[x, y - (j - (len(parts) - 1) / 2) * (6 if note["width"] >= 100 else 4)],
            height=size,
            align="center",
            valign="middle",
        )
        if token in AUTO:
            row.update(value="", parts=[dict(parameter=AUTO[token], sample="")])
        else:
            literal = re.sub(r"<[^<>]+>", "", s).strip(" -")
            if not literal:
                continue
            row.update(value=literal)
        yield dict(text=row)


def emit_book(model, emit):
    book = model["book"]
    for master in book["masters"]:
        w, h = master["size"]
        symbols = [dict(line=line) for line in master["lines"]]
        symbols.extend(s for note in master["labels"] for s in annotations(note))
        emit(
            "family",
            category="title_block",
            name=master["name"],
            types={"PLN": {}},
            parameters=[dict(name="Sheet Width", value=w), dict(name="Sheet Height", value=h)],
            symbols=symbols,
        )
    directions = {"Западный": "west", "Северный": "north", "Восточный": "east", "Южный": "south"}
    levels = {v["name"] for v in model["levels"].values()}
    views = set()
    skipped = 0
    for sheet in book["sheets"]:
        emit("sheet", number=sheet["number"], name=sheet["name"], title_block=sheet["master"] + ": PLN")
        for view in sheet["drawings"]:
            name = view.get("name", "").strip()
            if not name or (
                name not in levels and not (name.split()[0] in directions and "фасад" in name.lower())
            ):
                view["issue"] = "view not resolved"
                skipped += 1
                continue
            if name not in levels and name not in views:
                facing = directions[name.split()[0]]
                emit("elevation", facing=facing, name=name)
                views.add(name)
            emit("place", sheet=sheet["number"], view=name, at=view["at"], scale=view["scale"])
    if skipped:
        model["warnings"].append(f"Не размещено чертежей на листах: {skipped}.")
