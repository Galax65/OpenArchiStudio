"""Compile project descriptors into parametric BIMCraft forms and types."""

import json
import math
from itertools import accumulate, pairwise

from rof import check


class Families:
    """Share one family per formula graph. Equal overall sizes can have different types."""

    def __init__(self):
        self.by_shape = {}
        self.names = set()

    def register(self, item, category, label, values, forms, symbols=()):
        parameters = []
        for key, value in values.items():
            kind = "material" if isinstance(value, str) else "number" if key.startswith("Ratio") else "length"
            parameters.append(dict(name=key, kind=kind, value=value))
        schema = [(v["name"], v["kind"]) for v in parameters]
        shape = json.dumps((category, label, schema, forms, symbols), sort_keys=True)
        if shape not in self.by_shape:
            name = label
            n = 1
            while name in self.names:
                n += 1
                name = f"{label} · {n}"
            self.names.add(name)
            self.by_shape[shape] = dict(
                category=category, name=name, parameters=parameters, types={}, forms=forms, symbols=symbols
            )
        family = self.by_shape[shape]
        types = family["types"]
        axes = ("Width", "Depth", "Height") if category not in ("window", "door") else ("Width", "Height")
        size = " x ".join(f"{values[k]:g}" for k in axes)
        type_name = size
        n = 1
        while type_name in types and types[type_name] != values:
            n += 1
            type_name = f"{size} ({n})"
        types[type_name] = values
        item.update(family=family["name"], family_type=type_name)


def box(x0, x1, z0, z1, y0, y1, finish):
    form = {"profile": [[x0, y0], [x1, y0], [x1, y1], [x0, y1]], "from": z0, "to": z1}
    if finish:
        form["material"] = finish
    return form


def divisions(p, axis):
    offsets = (p.get(f"ifc_{order}{axis}offset", 0) for order in ("first", "second"))
    return [offset for offset in offsets if offset > 0]


def spans(values, dimension, cuts, bar, start, end):
    """Split an opening on ordered centre lines, leaving room for the bars."""
    intervals, bars = [], []
    previous = values["Frame"]
    for i, cut in enumerate(cuts, 1):
        centre = cut * values[dimension]
        half = values[bar] / 2
        check(
            previous < centre - half and centre + half < values[dimension] - values["Frame"], "invalid grid"
        )
        ratio = f"Ratio{dimension}{i}"
        values[ratio] = cut
        line = f"{dimension} * {ratio}"
        if dimension == "Width":
            line = "-Width / 2 + " + line
        low, high = line + f" - {bar} / 2", line + f" + {bar} / 2"
        intervals.append((start, low))
        bars.append((low, high))
        start, previous = high, centre + half
    intervals.append((start, end))
    return intervals, bars


LEFT, RIGHT = "-Width / 2", "Width / 2"
A, B = LEFT + " + Frame", RIGHT + " - Frame"
TOP, BACK, FACE = "Height - Frame", "HostHalf - Depth", "HostHalf"


def curved(values, window, round_window):
    """Elliptical head or circular window in a rectangular BIMCraft host cut."""
    forms = []
    shoulder = "Height / 2" if round_window else "Shoulder"
    mid = "HostHalf - Depth / 2"
    glass = "PanelFinish" if window else "Glazing"

    def profile(points, y0, y1, finish):
        forms.append({"plane": "xz", "profile": points, "from": y0, "to": y1, "material": finish})

    def point(i, inner=False):
        a = i * math.pi / 16
        inset = " - Frame" if inner else ""
        x = f"(Width / 2{inset}) * {abs(math.cos(a)):.7f}"
        if math.cos(a) < 0:
            x = "-" + x
        sign = " + " if i <= 16 else " - "
        z = f"{shoulder}{sign}(Height - {shoulder}{inset}) * {abs(math.sin(a)):.7f}"
        return [x, z]

    end = 32 if round_window else 16
    for start in range(0, end, 8):
        outside = [point(i) for i in range(start, start + 9)]
        inside = [point(i, True) for i in range(start, start + 9)]
        profile(outside + inside[::-1], BACK, FACE, "FrameFinish")
        corner = [RIGHT if start in (0, 24) else LEFT, "Height" if start < 16 else 0]
        profile([corner] + outside, "-HostHalf", "HostHalf", "Surround")
    inner = [point(i, True) for i in range(end + (0 if round_window else 1))]
    if not round_window:
        bottom = "Frame" if window else 0
        forms.extend(
            [
                box(LEFT, A, bottom, shoulder, BACK, FACE, "FrameFinish"),
                box(B, RIGHT, bottom, shoulder, BACK, FACE, "FrameFinish"),
            ]
        )
        if window:
            forms.append(box(LEFT, RIGHT, 0, "Frame", BACK, FACE, "FrameFinish"))
        inner.extend([[A, bottom], [B, bottom]])
    profile(inner, mid + " - Glass / 2", mid + " + Glass / 2", glass)
    if not window:
        forms.append(box("-Frame / 2", "Frame / 2", 0, TOP, BACK, FACE, "PanelFinish"))
        forms.append(box(A, B, 0, "Frame * 2", BACK, FACE, "PanelFinish"))
    return ("Круглое окно" if round_window else "Арочное окно" if window else "Арочная дверь"), forms, []


def grid(p, panels, values):
    xcuts, zcuts = divisions(p, "mullion"), divisions(p, "transom")
    # A full-height panel can border a pair of stacked lights.
    full = next((r[3] for r in panels if r[3] in (1, 3)), None)
    split = (
        len(panels) == 3 and len(xcuts) == len(zcuts) == 1 and full and {r[3] for r in panels} == {4, 5, full}
    )
    check(split or len(panels) == (len(xcuts) + 1) * (len(zcuts) + 1), "panel table and grid disagree")
    values["Glass"] = p.get("gs_glass_thk", 0)
    check(0 < values["Glass"] <= values["Depth"], "missing or invalid glazing thickness")
    if xcuts:
        values["Mullion"] = p.get("gs_mullion_w") or p.get("ifc_mullionthickness", 0)
        check(values["Mullion"] > 0, "missing mullion width")
    if zcuts:
        values["Transom"] = p.get("ifc_transomthickness", 0)
        check(values["Transom"] > 0, "missing transom height")
    columns, vertical = spans(values, "Width", xcuts, "Mullion", A, B)
    rows, horizontal = spans(values, "Height", zcuts, "Transom", "Frame", TOP)
    forms = [
        box(x0, x1, "Frame", TOP, BACK, FACE, "FrameFinish") for x0, x1 in [(LEFT, A), (B, RIGHT), *vertical]
    ]
    forms.extend(
        [
            box(LEFT, RIGHT, 0, "Frame", BACK, FACE, "FrameFinish"),
            box(LEFT, RIGHT, TOP, "Height", BACK, FACE, "FrameFinish"),
        ]
    )
    mid = "HostHalf - Depth / 2"
    for col, (x0, x1) in enumerate(columns):
        continuous = split and col == (0 if full == 1 else 1)
        if not continuous:
            for z0, z1 in horizontal:
                forms.append(box(x0, x1, z0, z1, BACK, FACE, "FrameFinish"))
        for j, (z0, z1) in enumerate([("Frame", TOP)] if continuous else rows):
            if split:
                panel = next(r for r in panels if r[3] == (full if continuous else 4 + j))
            else:
                panel = panels[col * len(rows) + j]
            inner_left, r, b, t = x0, x1, z0, z1
            if panel[0] > 0 and panel[1] > 0 and p.get("gs_sash_width") and not split:
                values["Sash"] = p["gs_sash_width"]
                inner_left, r, b, t = x0 + " + Sash", x1 + " - Sash", z0 + " + Sash", z1 + " - Sash"
                face = FACE + " + Sash / 2"
                back = FACE + " - Sash / 2"
                forms.extend(
                    [
                        box(x0, inner_left, b, t, back, face, "FrameFinish"),
                        box(r, x1, b, t, back, face, "FrameFinish"),
                        box(x0, x1, z0, b, back, face, "FrameFinish"),
                        box(x0, x1, t, z1, back, face, "FrameFinish"),
                    ]
                )
            forms.append(box(inner_left, r, b, t, mid + " - Glass / 2", mid + " + Glass / 2", "PanelFinish"))
    label = "Окно с боковой панелью" if split else f"Окно {len(columns)}×{len(rows)}"
    return label, forms, []


def leaves(p, panels, values):
    # Ratios may be measured to the rough opening. Normalize within the rebate.
    check(panels and all(row[1] > 0 for row in panels), "missing leaf widths")
    rebate = p.get("gs_rebate_width", 0)
    check(rebate < values["Frame"], "invalid rebate")
    if rebate:
        values["Rebate"] = rebate
    jamb = "(Frame - Rebate)" if rebate else "Frame"
    head = TOP + " + Rebate" if rebate else TOP
    start, end = LEFT + " + " + jamb, RIGHT + " - " + jamb
    depth = panels[0][0] or p.get("gs_leaf_thk", 0)
    check(0 < depth < values["Depth"] and all((r[0] or depth) == depth for r in panels), "invalid leaf depth")
    values["Leaf"] = depth
    joint = BACK + " + Leaf"
    forms, symbols = [], []
    for y0, y1, edge, top in [(joint, FACE, "Frame", TOP), (BACK, joint, jamb, head)]:
        forms.extend(
            [
                box(LEFT, LEFT + " + " + edge, 0, top, y0, y1, "FrameFinish"),
                box(RIGHT + " - " + edge, RIGHT, 0, top, y0, y1, "FrameFinish"),
                box(LEFT, RIGHT, top, "Height", y0, y1, "FrameFinish"),
            ]
        )
    if "TransomHeight" in values:
        head = "Height - TransomHeight"
        forms.extend(
            [
                box(A, B, head, head + " + Frame", BACK, FACE, "FrameFinish"),
                box(A, B, head + " + Frame", TOP, BACK, BACK + " + Glass", "Glazing"),
            ]
        )
    cumulative = list(accumulate(r[1] for r in panels))
    boundaries = [start]
    for i, width in enumerate(cumulative[:-1], 1):
        key = f"RatioLeaf{i}"
        values[key] = width / cumulative[-1]
        boundaries.append(f"{start} + (Width - 2 * {jamb}) * {key}")
    boundaries.append(end)
    for (x0, x1), row in zip(pairwise(boundaries), panels):
        if "Rail" in values:
            inner_left, r = x0 + " + Rail", x1 + " - Rail"
            t = head + " - Rail"
            forms.extend(
                [
                    box(x0, inner_left, 0, head, BACK, joint, "PanelFinish"),
                    box(r, x1, 0, head, BACK, joint, "PanelFinish"),
                    box(inner_left, r, 0, "Rail * 1.5", BACK, joint, "PanelFinish"),
                    box(inner_left, r, t, head, BACK, joint, "PanelFinish"),
                    box(
                        inner_left,
                        r,
                        "Rail * 1.5",
                        t,
                        BACK + " + Leaf / 2 - Glass / 2",
                        BACK + " + Leaf / 2 + Glass / 2",
                        "Glazing",
                    ),
                ]
            )
        else:
            forms.append(box(x0, x1, 0, head, BACK, joint, "PanelFinish"))
        # Only draw a swing for the observed side codes and operation.
        if row[2] == 1 and row[3] in (1, 2, 3):
            x, first, last = (x0, -90, 0) if row[3] != 3 else (x1, 180, 270)
            radius = f"({x1}) - ({x0})"
            symbols.extend(
                [
                    dict(line=[[x, BACK], [x, f"{BACK} - ({radius})"]], subcategory="Opening"),
                    dict(
                        arc={"centre": [x, BACK], "radius": radius, "from": first, "to": last},
                        subcategory="Opening",
                    ),
                ]
            )
    return f"Дверь · {len(panels)}", forms, symbols


def opening(registry, item, model):
    p = model["parts"][item["part"]]["parameters"]
    kind = item["kind"]
    window = kind == "window"
    values = dict(Width=item["width"], Height=item["height"], HostHalf=item["host_half"])
    if window:
        values["Sill Height"] = item["sill"]
    panels = p.get(f"ifc_{kind}panel", ())
    try:
        check(panels, "no usable panel table")
        dims = values.copy()
        dims["Frame"] = p.get("ifc_liningthickness") or p.get("gs_frame_width", 0)
        dims["Depth"] = p.get("ifc_liningdepth") or p.get("gs_frame_thk", 0)
        check(
            0 < 2 * dims["Frame"] < min(item["width"], item["height"])
            and 0 < dims["Depth"] <= max(item["width"], item["height"]),
            "invalid frame",
        )
        for key, field in [
            ("FrameFinish", "gs_frame_mat"),
            ("PanelFinish", "gs_glass_mat" if window else "gs_leaf_mat"),
        ]:
            surface = model["surfaces"].get(p.get(field))
            check(surface, "missing surface reference")
            dims[key] = surface["name"]
        circle = window and p.get("gs_masonry_arch_int") == 7 and p.get("gs_res", 0) > 0
        spring = p.get("gs_shoulderheight" if window else "gs_shoulder_h", 0)
        arch = p.get("gs_masonry_arch_int") == 5 and dims["Frame"] < spring < dims["Height"] - dims["Frame"]
        if not window:
            if (
                p.get("ms_slidingwidth")
                and len(panels) == 1
                and not panels[0][1]
                and p.get("gs_leaf_panel_width")
            ):
                count = round(p.get("ac_leaf_width", 0) / p["gs_leaf_panel_width"])
                check(1 <= count <= 8, "unknown sliding configuration")
                panels = [(p.get("gs_leaf_thk", 0), 1, 0, 0)] * count
            transom = p.get("ifc_transomoffset", 0)
            if dims["Frame"] < transom < dims["Height"] - 2 * dims["Frame"]:
                dims["TransomHeight"] = dims["Height"] - transom
            glazing = model["surfaces"].get(p.get("gs_leaf_glass_mat") or p.get("gs_glass_mat"))
            if glazing and (p.get("glass_area_mm2") or "TransomHeight" in dims or arch):
                dims.update(Glazing=glazing["name"], Glass=p.get("gs_glass_thk") or 10)
                if p.get("glass_area_mm2") and not arch:
                    dims["Rail"] = min(dims["Width"] / (5 * len(panels)), dims["Height"] / 8, 95)
        if circle or arch:
            dims["Surround"] = model["surfaces"][item["host_surface"]]["name"]
            if window:
                dims["Glass"] = p.get("gs_glass_thk") or 10
            if arch:
                dims["Shoulder"] = spring
            check(window or "Glazing" in dims, "unknown arch infill")
            label, forms, symbols = curved(dims, window, circle)
            item["rectangular_host_cut"] = True
        else:
            label, forms, symbols = (grid if window else leaves)(p, panels, dims)
            if not window and p.get("ms_slidingwidth"):
                label = "Раздвижная дверь"
            if not window and p.get("ifc_casingthickness") and p.get("ifc_casingdepth"):
                dims.update(Casing=p["ifc_casingthickness"], Trim=p["ifc_casingdepth"])
                left = LEFT + " - Casing + Frame / 3"
                right = RIGHT + " + Casing - Frame / 3"
                for y0, y1 in [(FACE, FACE + " + Trim"), ("-HostHalf - Trim", "-HostHalf")]:
                    forms.extend(
                        [
                            box(left, left + " + Casing", 0, TOP, y0, y1, "FrameFinish"),
                            box(right + " - Casing", right, 0, TOP, y0, y1, "FrameFinish"),
                            box(left, right, TOP, "Height + Casing - Frame / 3", y0, y1, "FrameFinish"),
                        ]
                    )
    except ValueError as exc:
        # Keep the native hosted cut and dimensions. Never imply details were recovered.
        item.update(conversion="opening-proxy", reason=str(exc))
        label = "Окно" if window else "Дверь"
        forms = [box(LEFT, RIGHT, 0, "Height", "-HostHalf", FACE, None)]
        registry.register(item, kind, f"PLN · {label} · Габарит", values, forms)
        return
    item.update(conversion="panel-table", panel_count=len(panels))
    registry.register(item, kind, "PLN · " + label, dims, forms, symbols)


def size_types(registry, model):
    """Offer reusable size types when a free object's placement is not decoded.

    Do not place the type, guess the origin, or instantiate subordinate objects.
    """
    for row in model["occurrences"]:
        if row["role"] not in ("unresolved-placement", "unresolved") or "owner" not in row:
            continue
        p = model["parts"][row["part"]]["parameters"]
        sizes = [p.get(k, 0) for k in ("a", "b", "zzyzx")]
        if not all(0 < x <= 1e6 for x in sizes):
            row.update(conversion="unresolved", reason="no usable 3D dimensions")
            continue
        values = dict(zip(("Width", "Depth", "Height"), sizes))
        forms = [box(LEFT, RIGHT, 0, "Height", "-Depth / 2", "Depth / 2", None)]
        registry.register(row, "generic", "PLN · Габарит", values, forms)
        row.update(conversion="unplaced-size", reason="no verified shape or placement")
