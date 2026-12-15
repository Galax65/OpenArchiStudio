"""Experimental offline import of compatible AC27 ROF records into BIMCraft."""

import argparse
import collections
import json
import math
import struct
import subprocess
import uuid
from pathlib import Path

import components
import descriptors
import families
import materials
import paper
import solids
from rof import check, num, records

# Raw ODB class GUIDs in file order. Numeric directory tags are not stable.
CLASSES = {
    bytes.fromhex(k): name
    for name, k in {
        "surface": "e02affd5ddebb549a850b5cfe9e0b438",
        "building": "9b5e0c2b5e608f4baaaecc166f03bee5",
        "photo": "057dc524136d20458ffae7542785ab12",
        "params": "7d22db11e4dbaf4588b66fddea993f71",
        "object": "c3ceefdbbf1b6748b8b3c4f7c859df61",
        "tread": "af5e42b03c166c41b030050e538b85e0",
        "riser": "81aed3bfc0d25f4dbadaa005458c7c3e",
        "stair-member": "9db37a3173e252488ab31223970e418f",
        "stair-plate": "f1312736815df449b6a196fb6801128b",
        "marker": "be1d4f9e62936f459b2f6abb72028bbc",
        "part": "3da3fc2b38bde349bf6d52ac8b850b9f",
        "master": "dd231e04ca9f534a96338865f82a3a40",
        "layout": "3cafac32b8269345926cf81a205550ba",
        "drawref": "4d243b8ca4a5d645b917ce005c1c6161",
        "drawing": "528cbe2db393b546a0a92492c45c2ab3",
        "note": "ae7ec0e62a5a974595a973e7543ac91e",
        "line": "737dfebd781cca4a809b1b25747e3126",
        "border": "228bdcb06dadf14b97335077b6588fc4",
        "wall": "8245654faf33524eabfcc35d46765ec4",
        "foot": "0d9d7c5f4ba84042a67df1458abafd0e",
        "vertical": "ff774432267a534da38e8f39f678c2b8",
        "window": "a061f1934e4cf74da1004fd0e8c4f1e1",
        "door": "8976f0d8fa9cbe4faeb40a60b8e667ee",
        "floor": "75125c944879d44187449d22d72ca486",
        "column": "85ebe813335aa347a4d41e05296aec7e",
        "colseg": "ab821a7acd69e640a7d876564f981cf9",
        "profile": "551919c4c687b64fb0745f094fe9f6a6",
        "beam": "85d2c2a57c5a684a95549eda9d4556ca",
        "beamseg": "c67babcb3ae033419161c28ed3368672",
        "database": "256b04bcd6271a46a6e56fa0e8594a95",
        "storeys": "cbb8a72f33eed6488daa8a3fe02bddea",
        "bounds": "d3858d46688b6d48903456beaad7ad95",
        "story": "67acb6252b597048912d3fd0d55006c9",
        "morph": "7b3c36e60e94eb4daf958b3b39e86bd2",
        "body": "ad8c58f158255c49820bf3bcf4651007",
        "stair": "157f0ffab429054980fac6769109847b",
        "roof": "21764c9de9512345a3baf2121777bcbe",
    }.items()
}
MARK = dict(wall=126, floor=114, stair=114, roof=126, column=662, morph=110, beam=666, window=211, door=211)


def label(v, i):
    size = num(v, i - 4)
    check(size < 256 and i + size * 2 <= len(v), "UTF16 string")
    return v[i : i + size * 2].decode("utf-16le")


def doubles(v, i, n):
    values = struct.unpack_from("<%dd" % n, v, i)
    check(all(abs(x) < 1e5 for x in values), "coordinate")
    return values


def mm(v, i, n=1):
    values = [round(x * 1000, 5) for x in doubles(v, i, n)]
    return values if n > 1 else values[0]


def mesh(body, transform):
    # This project has convex solids with a vertex table and edge-to-face adjacency.
    a, b, c, x, d, e, f, y, g, h, k, z = doubles(transform, 129, 12)
    check((a, b, c, d, e, f, g, h, k) == (1, 0, 0, 0, 1, 0, 0, 0, 1), "morph rotation")
    n = num(body, 195)
    check(n in (8, 14), "unexpected solid")
    verts = [[round(q + t * 1000, 5) for q, t in zip(mm(body, 199 + 24 * j, 3), (x, y, z))] for j in range(n)]
    start = 199 + 24 * n
    m = num(body, start + 4)
    check(m in (12, 21), "unexpected edge count")
    sides = collections.defaultdict(list)
    for i in range(m):
        p, q, r, s = struct.unpack_from("<4I", body, start + 16 + 24 * i)
        check(p < n and q < n and p != q and r != s, "edge")
        for face in (r, s):
            sides[face].append((p, q))
    check(n - m + len(sides) == 2, "solid topology")
    center = [sum(w) / n for w in zip(*verts)]
    polygons = []
    for edges in sides.values():
        u, v = edges.pop()
        face = [u, v]
        while edges:
            j = next(i for i, edge in enumerate(edges) if face[-1] in edge)
            p, q = edges.pop(j)
            face.append(p + q - face[-1])
        check(face.pop() == u and len(face) >= 3, "open loop")
        a, b, c = (verts[i] for i in face[:3])
        normal = [
            (b[i] - a[i]) * (c[j] - a[j]) - (c[i] - a[i]) * (b[j] - a[j]) for i, j in [(1, 2), (2, 0), (0, 1)]
        ]
        volume = sum((x - y) * d for x, y, d in zip(a, center, normal))
        check(abs(volume) > 0.01, "flat face")
        if volume < 0:
            face.reverse()
        polygons.append(face)
    return dict(vertices=verts, faces=polygons)


def extract(content, out, approved):
    objects = {}
    groups = collections.defaultdict(list)
    count = 0
    for guid, v in records(content):
        count += 1
        role = CLASSES.get(v[:16])
        if role:
            groups[role].append(guid)
            objects[guid] = v

    def link(v, role):
        targets = {
            v[i : i + 16]
            for i in range(len(v) - 15)
            if v[i : i + 16] in objects and CLASSES[objects[v[i : i + 16]][:16]] == role
        }
        check(len(targets) == 1, ("ambiguous or missing link", role))
        return targets.pop()

    def group(role):
        return [objects[k] for k in groups[role]]

    def many(v, role):
        return [
            objects[key]
            for key in dict.fromkeys(
                v[i : i + 16]
                for i in range(len(v) - 15)
                if v[i : i + 16] in objects and CLASSES[objects[v[i : i + 16]][:16]] == role
            )
        ]

    def one(v, role):
        return objects[link(v, role)]

    attrs = materials.attributes(group)
    book = paper.layout_book(group, many, one)
    parts, occurrences = descriptors.catalogue(groups, objects, many)
    levels = {}
    index = {}
    for guid in groups["story"]:
        v = objects[guid]
        db = link(v, "database")
        i = num(v, 60, 2)
        name = label(v, 68)
        check(name == label(objects[db], 53) and i not in levels, "level mismatch")
        index[db] = i
        levels[i] = dict(name=name, guid=str(uuid.UUID(bytes_le=guid)))
    # The project table includes the next elevation above the last storey.
    # Join in order and verify each name before trusting its height.
    tables = group("storeys")
    if len(tables) == 1:
        table = tables[0]
        cursor = 52
        for i in sorted(levels):
            name = label(table, cursor + 14)
            check(name == levels[i]["name"], "storey table mismatch")
            levels[i]["elevation"] = mm(table, cursor)
            cursor += 19 + 2 * num(table, cursor + 10)
    walls = {}
    items = []
    for guid in groups["object"]:
        v = objects[guid]
        refs = many(v, "part")
        if len(refs) != 1:
            continue
        row = occurrences[id(refs[0])]
        if row["role"] != "unresolved-placement":
            continue
        # A drawing database or parent symbol is not a model placement.
        db = many(v, "database")
        boxes = many(v, "bounds")
        if len(db) != 1 or len(boxes) != 1 or len(v) < 216:
            continue
        floor = next((idx for key, idx in index.items() if objects[key] is db[0]), None)
        if floor is None:
            continue
        p = parts[row["part"]]["parameters"]
        try:
            item = components.placement(v, boxes[0], p)
            item.update(
                mark=label(v, 216), kind="object", source_guid=row["owner"], level=floor, part=row["part"]
            )
        except (ValueError, struct.error) as error:
            row["placement_issue"] = str(error)
            continue
        items.append(item)
        row["role"] = "object"
    for kind, offset in MARK.items():
        for guid in groups[kind]:
            v = objects[guid]
            floor = index[link(v, "database")]
            item = dict(
                kind=kind, source_guid=str(uuid.UUID(bytes_le=guid)), mark=label(v, offset), level=floor
            )
            item.update(materials.apply(v, kind, one, attrs))
            if kind == "wall":
                x, y, u, w = mm(v, 140, 4)
                t, other = mm(v, 217, 2)
                bbox = mm(objects[link(v, "foot")], 55, 4)
                check(
                    t == other and (x == u or y == w) and t == min(bbox[2] - bbox[0], bbox[3] - bbox[1]),
                    "wall extent",
                )
                height = mm(v, 293)
                vertical = many(v, "vertical")
                visible = height
                if vertical:
                    check(len(vertical) == 1, "wall vertical constraint")
                    cut_top, top = mm(vertical[0], 110, 2)
                    visible = height - (top - cut_top)
                    for i, elev in ((floor, top - height), (floor + 1, top)):
                        if i in levels:
                            levels[i].setdefault("elevation", elev)
                alias = "wall" + str(len(walls) + 1)
                check(0 < visible <= height, "wall height")
                item.update(
                    points=[[u, w], [x, y]], thickness=t, height=visible, nominal_height=height, alias=alias
                )
                walls[guid] = item
            elif kind in ("window", "door"):
                ref = one(v, "part")
                item["part"] = occurrences[id(ref)]["part"]
                host = walls[link(v, "wall")]
                length = math.dist(*host["points"])
                width, height = mm(v, 123, 2)
                item["host_half"] = host["thickness"] / 2

                # The story-linked sill uses the window's database, which can
                # differ from the host story by an entire floor.
                sill = mm(v, 287)
                if sill:
                    sill = round(sill + levels[floor]["elevation"] - levels[host["level"]]["elevation"], 5)
                else:
                    sill = mm(v, 255)
                item.update(
                    host=host["alias"],
                    host_surface=host["base_surface"],
                    database_level=floor,
                    level=host["level"],
                    width=width,
                    height=height,
                    offset=length - mm(v, 247),
                    sill=sill,
                    reflected=bool(v[118]),
                )
                check(width / 2 <= item["offset"] <= length - width / 2, "opening extent")
            elif kind == "floor":
                n, k = num(v, 337), num(v, 345)
                check(3 < n < 200 and 0 < k <= n // 4, "slab contours")
                pts = [mm(v, 365 + 16 * j, 2) for j in range(n)]
                ends = [num(v, 365 + 16 * n + 4 * j) for j in range(k + 1)]
                check(ends[0] == 0 and ends[-1] == n, "contour limits")
                loops = []
                for begin, end in zip(ends, ends[1:]):
                    check(end - begin >= 4 and pts[begin] == pts[end - 1], "open profile")
                    loops.append(pts[begin : end - 1])
                item.update(boundary=loops[0], openings=loops[1:], thickness=mm(v, 145))
            elif kind in ("column", "beam"):
                col = kind == "column"
                segment = objects[link(v, "colseg" if col else "beamseg")]
                width, depth = mm(objects[link(segment, "profile")], 79, 2)
                x, y, z, u, w, h = mm(v, 119 if col else 123, 6)
                item.update(width=width, depth=depth)
                if col:
                    check([x, y] == [u, w], "sloping column")
                    item.update(at=[x, y], height=h - z, base_offset=z)
                else:
                    item.update(points=[[x, y], [u, w]], offset=z, end_offset=h)
            elif kind == "roof":
                pts = [mm(v, 462 + 16 * j, 2) for j in range(5)]
                check(pts.pop() == pts[0], "roof contour")
                axis = [mm(v, 357, 2), mm(v, 373, 2)]
                side = next(i for i in range(4) if [pts[i], pts[(i + 1) % 4]] == axis)
                item.update(
                    boundary=pts,
                    offset=mm(v, 340),
                    slope=doubles(v, 349, 1)[0],
                    thickness=mm(v, 141),
                    gables=[j for j in range(4) if j != side],
                )
            elif kind == "stair":
                # Matched project subelements, not nominal library dimensions.
                risers = len(many(v, "riser"))
                check(
                    4 <= risers <= 256 and risers % 2 == 0 and risers == len(many(v, "tread")), "stair runs"
                )
                item.update(
                    origin=mm(v, 9903, 2),
                    path=[mm(v, 3325 + 16 * j, 2) for j in range(4)],
                    width=mm(v, 10031),
                    tread=mm(v, 2620),
                    risers=risers,
                )
            elif kind == "morph":
                item.update(mesh(objects[link(v, "body")], v))
            items.append(item)
    check(all("elevation" in lev for lev in levels.values()), "missing storey elevations")
    return dict(
        **attrs,
        book=book,
        warnings=[],
        parts=parts,
        occurrences=list(occurrences.values()),
        images=materials.images(group, out, approved),
        records=count,
        units="mm",
        levels=levels,
        items=items,
        counts=dict(collections.Counter(i["kind"] for i in items)),
        host_adjustments=sum("database_level" in v and v["database_level"] != v["level"] for v in items),
    )


def export(model, out):
    levels = model["levels"]
    elements = model["items"]
    lines = []

    def emit(cmd, **params):
        lines.append(
            cmd + " " + json.dumps(params, ensure_ascii=False, separators=(",", ":"), allow_nan=False)
        )

    for i, lev in sorted(levels.items()):
        params = dict(name=lev["name"], elevation=lev["elevation"])
        if i < 2:
            emit("modify", id=100000 + i, **params)
        else:
            emit("level", **params)
    materials.emit_materials(model, emit)
    registry = families.Families()
    for v in elements:
        if v["kind"] == "object":
            components.build(registry, v, model)
        elif "part" in v:
            families.opening(registry, v, model)
        elif v["kind"] == "morph" and not solids.extrusion(registry, v, model):
            v.update(conversion="mesh")
    families.size_types(registry, model)
    for family in registry.by_shape.values():
        emit("family", **family)
    model["coverage"] = descriptors.summary(model)
    types = {}
    geometry = collections.defaultdict(list)
    for v in elements:
        kind, i = v["kind"], v["level"]
        level = levels[i]["name"]
        if kind == "object":
            emit(
                "component",
                family=v["family"],
                type=v["family_type"],
                at=v["at"],
                offset=v["offset"],
                angle=v["angle"],
                mirrored=v["mirrored"],
                level=level,
            )
            continue
        if kind == "morph":
            if v["conversion"] == "extrusion":
                emit(
                    "component",
                    family=v["family"],
                    type=v["family_type"],
                    at=v["at"],
                    offset=v["offset"],
                    level=level,
                )
            else:
                geometry[i].append(v)
            continue
        if kind == "stair":
            dx, dy = v["origin"]
            a, b, c, d = v["path"]
            width = v["width"]
            n = v["risers"] // 2
            step = v["tread"]
            x1, x2 = dx + a[0] - width / 2, dx + c[0] - width / 2
            y0 = dy + a[1]
            y1 = y0 + (n - 1) * step
            yl = dy + b[1] + width / 2
            sketch = []
            for j in range(n):
                y = round(y0 + j * step, 4)
                sketch.append(dict(riser=[[x1, y], [x1 + width, y]]))
            sketch[-1]["outline"] = [[x1, y1], [x2 + width, y1], [x2 + width, yl], [x1, yl]]
            for j in range(n):
                y = round(y1 - j * step, 4)
                sketch.append(dict(riser=[[x2 + width, y], [x2, y]]))
            emit(
                "stair",
                level=level,
                top_level=levels[i + 1]["name"],
                sketch=sketch,
                width=width,
                railings=False,
            )
            continue
        dims = {key: v[key] for key in ("thickness", "width", "depth") if key in v}
        if "part" in v:
            params = dict(
                type=v["family_type"],
                level=level,
                family=v["family"],
                wall="@" + v["host"] + ".ids.0",
                offset=v["offset"],
            )
            if kind == "window":
                params["sill"] = v["sill"]
            elif v["reflected"]:
                params["flip_hand"] = True
            emit(kind, **params)
            continue
        base = v["base_surface"]
        key = (kind, *dims.values(), base)
        if key not in types:
            types[key] = "PLN " + kind + " " + "x".join(f"{x:g}" for x in dims.values())
            types[key] += f" · {base}"
            mat = model["surfaces"][base]["name"]
            if "thickness" in dims:
                dims = {"layers": [dict(function="structure", material=mat, thickness=dims["thickness"])]}
            elif kind == "beam":
                dims["material"] = mat
            emit("type", category=kind, name=types[key], **dims)
        params = dict(type=types[key], level=level)

        def fields(*args):
            params.update({k: v[k] for k in args})

        if kind == "wall":
            fields("points", "height")
            params["location"] = "exterior-finish"
            emit("@" + v["alias"] + " = wall", **params)
            continue
        if kind == "floor":
            fields("boundary", "openings")
        elif kind == "roof":
            fields("boundary", "offset", "slope", "gables")
        elif kind == "column":
            fields("at", "base_offset", "height")
        elif kind == "beam":
            fields("points", "offset", "end_offset")
            params["justify"] = "top"
        emit(kind, **params)
        if kind == "column" or (kind == "floor" and base != v["surface"]):
            # Column types have no material field. A slab's top override
            # should leave the concrete core and bottom unchanged.
            emit(
                "paint",
                id="$last",
                face="all" if kind == "column" else "top",
                material=model["surfaces"][v["surface"]]["name"],
            )
    for i, parts in sorted(geometry.items()):
        obj = ["mtllib morphs.mtl"]
        base = 1
        for part in parts:
            obj.append("o " + part["mark"].replace("\n", " ").replace("\r", " "))
            obj.append("usemtl " + model["surfaces"][part["surface"]]["name"])
            obj.extend("v " + " ".join(str(x) for x in xyz) for xyz in part["vertices"])
            for face in part["faces"]:
                for k in range(1, len(face) - 1):
                    obj.append("f %d %d %d" % (base + face[0], base + face[k], base + face[k + 1]))
            base += len(part["vertices"])
        path = "morphs-" + str(i) + ".obj"
        (out / path).write_text("\n".join(obj) + "\n", encoding="utf-8")
        emit("import_mesh", path=path, units="mm", up="z", level=levels[i]["name"])
    mtl = []
    for i in sorted({v["surface"] for v in elements if v.get("conversion") == "mesh"}):
        row = model["surfaces"][i]
        rgb = bytes.fromhex(row["color"][1:])
        mtl.extend(
            [
                "newmtl " + row["name"],
                "Kd " + " ".join(str(x / 255) for x in rgb),
                "d " + str(1 - row["transparency"] / 100),
            ]
        )
    if mtl:
        (out / "morphs.mtl").write_text("\n".join(mtl) + "\n", encoding="utf-8")
    # Retain unplaced images in the project asset library. BIMCraft keeps
    # their picture entry when the temporary in-memory placement is removed.
    for i, record in enumerate(model["images"]):
        if record["role"] == "embedded":
            emit(f"@pic{i} = image", path=record["path"], name=f"PLN {i + 1}")
            emit("delete", ids=[f"@pic{i}"])
    paper.emit_book(model, emit)
    if model["warnings"]:
        (out / "warnings.txt").write_text("\n".join(model["warnings"]), encoding="utf-8")
    (out / "model.json").write_text(
        json.dumps(model, ensure_ascii=False, indent=2, allow_nan=False), encoding="utf-8"
    )
    (out / "build.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")


def build(out, cli):
    args = [str(cli.resolve()), "run", "--script", "build.txt"]
    for ext in ["bimc", "ifc", "glb"]:
        args += ["--save", "model." + ext]
    proc = subprocess.run(args, cwd=out, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if proc.returncode:
        raise SystemExit(proc.stderr.decode("utf-8", errors="replace")[-1000:])
    for line in proc.stdout.splitlines():
        if line.startswith(b"{"):
            res = json.loads(line)
            if "left_out" in res and res["left_out"]:
                print("BIMCraft left out:", str(res["left_out"])[:400])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pln", type=Path)
    parser.add_argument("output", type=Path, help="new output folder")
    parser.add_argument(
        "--approved-image",
        action="append",
        default=[],
        metavar="SHA256",
        help="retain this specific project PNG as an asset only if you have the rights",
    )
    parser.add_argument("--cli", type=Path, help="local BIMCraft CLI executable")
    args = parser.parse_args()
    check(args.pln.stat().st_size <= 128 << 20, "input too large")
    data = args.pln.read_bytes()
    args.output.mkdir(parents=True, exist_ok=False)
    model = extract(data, args.output, set(args.approved_image))
    export(model, args.output)
    print(
        "Sheets",
        len(model["book"]["sheets"]),
        "masters",
        len(model["book"]["masters"]),
        "images included",
        sum("path" in i for i in model["images"]),
    )
    print(model["counts"], "database / host differences:", model["host_adjustments"])
    print(model["coverage"])
    if args.cli:
        build(args.output, args.cli)


if __name__ == "__main__":
    main()
