"""Recover a parametric extrusion from matching caps and all connecting edges."""

from itertools import pairwise


def edges(face):
    return pairwise([*face, face[0]])


def profile(vertices, faces, axes, low, high):
    u, v, w = axes
    ends = []
    for height in (low[w], high[w]):
        caps = [face for face in faces if all(vertices[i][w] == height for i in face)]
        if len(caps) != 1:
            return
        ends.append(caps[0])
    bottom, top = ends
    if len(bottom) != len(top) or len(bottom) * 2 != len(vertices):
        return

    def uv(i):
        return vertices[i][u], vertices[i][v]

    other = {uv(i): i for i in top}
    if len(other) != len(top) or set(map(uv, bottom)) != other.keys():
        return
    sides = {frozenset((i, j, other[uv(i)], other[uv(j)])) for i, j in edges(bottom)}
    actual = {frozenset(f) for f in faces if f not in ends}
    if sides != actual or len(actual) != len(bottom):
        return
    points = list(map(uv, bottom))
    if sum(x * b - y * a for (x, y), (a, b) in edges(points)) < 0:
        points.reverse()
    # Canonical winding and start vertex let different sizes share a sketch.
    start = points.index(min(points))
    return points[start:] + points[:start]


def extrusion(registry, item, model):
    vertices, faces = item["vertices"], item["faces"]
    low = list(map(min, zip(*vertices)))
    high = list(map(max, zip(*vertices)))
    dims = ("Width", "Depth", "Height")
    sizes = [round(b - a, 5) for a, b in zip(low, high)]
    if min(sizes) <= 0:
        return False
    for plane, axes in (("xy", (0, 1, 2)), ("xz", (0, 2, 1)), ("yz", (1, 2, 0))):
        points = profile(vertices, faces, axes, low, high)
        if points:
            break
    else:
        return False

    values = dict(zip(dims, sizes))
    values["Finish"] = model["surfaces"][item["surface"]]["name"]
    # Preserve the measured shape when resized, exposing internal ordinates as ratios.
    controls = {}
    for axis in axes[:2]:
        coordinates = sorted({q[axis] for q in vertices})
        for i, x in enumerate(coordinates[1:-1], 1):
            key = f"Ratio{dims[axis]}{i}"
            controls[axis, x] = key
            values[key] = (x - low[axis]) / sizes[axis]

    def coordinate(axis, x):
        d = dims[axis]
        if x == low[axis]:
            return 0 if axis == 2 else "-" + d + " / 2"
        if x == high[axis]:
            return d if axis == 2 else d + " / 2"
        return ("" if axis == 2 else "-" + d + " / 2 + ") + d + " * " + controls[axis, x]

    u, v, w = axes
    form = {
        "plane": plane,
        "profile": [[coordinate(u, x), coordinate(v, y)] for x, y in points],
        "from": coordinate(w, low[w]),
        "to": coordinate(w, high[w]),
        "material": "Finish",
    }
    label = f"PLN · Профиль {plane.upper()} · {len(points)}"
    registry.register(item, "generic", label, values, [form])
    item.update(conversion="extrusion", at=[(a + b) / 2 for a, b in zip(low[:2], high[:2])], offset=low[2])
    return True
