"""Parametric approximations from placement, project size, feature and surface fields.

All sketches are independent BIMCraft constructions. No family-name catalogue,
external geometry, texture, program or library file is consulted.
"""

import math
import struct

from families import box
from rof import check


def placement(v, bounds, p, *, header_shift=0):
    x, y, radians, elev, width, depth = struct.unpack_from("<6d", v, 129 + header_shift)
    left, right, bottom, top = struct.unpack_from("<4d", bounds, 48)
    anchor = struct.unpack_from("<2d", bounds, 114)
    check(
        all(abs(n) < 1e5 for n in (x, y, radians, elev, width, depth, left, right, bottom, top)),
        "invalid placement",
    )
    check(math.dist(anchor, (x, y)) < 0.0001 and left < right and bottom < top, "unverified footprint")
    height = p.get("fullheight") or p.get("zzyzx", 0)
    check(0.001 < width < 100 and 0.001 < depth < 100 and 1 < height < 1e5, "invalid component dimensions")
    # AC local X reflection is a half turn plus BIMCraft's local Y reflection.
    reflected = bool(v[124 + header_shift])
    angle = (math.degrees(radians) + (180 if reflected else 0)) % 360
    # Most components are floor based. Only apply a local elevation when
    # both limits describe the actual height (1/0 are common placeholders).
    lo, hi = p.get("ac_bottomlevel", 0), p.get("ac_toplevel", 0)
    offset = elev * 1000 + (lo if abs(hi - lo - height) < 0.1 else 0)
    centre = [round(500 * (left + right), 5), round(500 * (bottom + top), 5)]
    # For fixtures with projecting grab bars the plan envelope is asymmetric.
    # Place the bowl by the wall connection rather than by the rail envelope.
    if p.get("ifc_subtype") == 33 and p.get("ifc_predefinedtype") == 10:
        if p.get("icornercisterntype"):
            depth = max(depth, (top - bottom) - 0.02)
        centre = [
            round(1000 * (x + math.sin(radians) * depth * 0.5), 5),
            round(1000 * (y - math.cos(radians) * depth * 0.5), 5),
        ]
    if p.get("ifc_subtype") == 33 and p.get("ifc_predefinedtype") == 8 and p.get("h_stand"):
        offset += max(0, p["h_stand"] - p.get("frontheightfrombottom", height * 0.22))
    if p.get("ifc_subtype") == 33 and p.get("ifc_predefinedtype") == 5 and p.get("hcountertop"):
        offset = elev * 1000 + p["hcountertop"] - height
    return dict(
        at=centre,
        anchor=[round(x * 1000, 5), round(y * 1000, 5)],
        offset=round(offset, 5),
        angle=round(angle, 7),
        mirrored=reflected,
        footprint=[round(n * 1000, 5) for n in (left, bottom, right, top)],
        width=round(width * 1000, 5),
        depth=round(depth * 1000, 5),
        height=height,
    )


def coord(axis, t):
    """Normalized design coordinates, centered in plan, based at zero in Z."""
    if isinstance(t, str):
        return t
    if axis != "Height":
        t -= 0.5
    if abs(t) < 1e-8:
        return 0
    return ("-" if t < 0 else "") + axis + " * " + str(round(abs(t), 7))


class Assembly:
    def __init__(self, item, p, surfaces):
        self.p, self.surfaces = p, surfaces
        self.item = item
        self.dims = dict(Width=item["width"], Depth=item["depth"], Height=item["height"])
        self.forms = []

    def finish(self, name, *fields):
        for field in fields:
            index = self.p.get(field)
            if index in self.surfaces:
                self.dims[name] = self.surfaces[index]["name"]
                return name
        return None

    def block(self, x0, x1, y0, y1, z0, z1, mat):
        self.forms.append(
            box(
                coord("Width", x0),
                coord("Width", x1),
                coord("Height", z0),
                coord("Height", z1),
                coord("Depth", y0),
                coord("Depth", y1),
                mat,
            )
        )

    def oval(self, x, y, rx, ry, z0, z1, mat, vertical=False):
        plane = "xz" if vertical else "xy"
        v, w = ("Height", "Depth") if vertical else ("Depth", "Height")
        profile = []
        for i in range(24):
            a = math.tau * i / 24
            profile.append([coord("Width", x + rx * math.cos(a)), coord(v, y + ry * math.sin(a))])
        form = {"plane": plane, "profile": profile, "from": coord(w, z0), "to": coord(w, z1)}
        if mat:
            form["material"] = mat
        self.forms.append(form)

    def rim(self, points, base, finish):
        # Build a hollow basin with a raised edge and a separate bottom.
        def loop(vertices):
            return [[coord("Width", x), coord("Depth", y)] for x, y in vertices]

        def inside(q):
            return tuple(0.5 + (x - 0.5) * 0.8 for x in q)

        material = {"material": finish} if finish else {}
        self.forms.append(
            {
                "profile": loop(points),
                "from": coord("Height", base - 0.09),
                "to": coord("Height", base),
                **material,
            }
        )
        for i, b in enumerate(points):
            a = points[i - 1]
            self.forms.append(
                {
                    "profile": loop([a, b, inside(b), inside(a)]),
                    "from": coord("Height", base),
                    "to": "Height",
                    **material,
                }
            )

    def legs(self, top, mat, size=0.075, inset=0.04):
        for x in (inset, 1 - size - inset):
            for y in (inset, 1 - size - inset):
                self.block(x, x + size, y, y + size, 0, top, mat)

    def table(self):
        p = self.p
        top = self.finish("TopFinish", "gs_top_mat")
        leg = self.finish("SupportFinish", "gs_leg_mat")
        thick = p.get("thicktabletop") or p.get("gs_table_thickness") or self.dims["Height"] * 0.06
        self.dims["TopThickness"] = min(thick, self.dims["Height"] * 0.4)
        z = "Height - TopThickness"
        if (p.get("itypetableend") or p.get("temp_aa")) and abs(self.dims["Width"] - self.dims["Depth"]) < 1:
            self.oval(0.5, 0.5, 0.5, 0.5, z, 1, top)
            self.legs(z, leg, 0.05, 0.16)
            return "Круглый стол"
        self.block(0, 1, 0, 1, z, 1, top)
        self.dims["LegWidth"] = min(
            0.14 * min(self.dims["Width"], self.dims["Depth"]),
            p.get("legwidth") or p.get("gs_leg_width") or 42,
        )
        for x in ("-Width * 0.43", "Width * 0.43 - LegWidth"):
            for y in ("-Depth * 0.43", "Depth * 0.43 - LegWidth"):
                self.block(x, x + " + LegWidth", y, y + " + LegWidth", 0, z, leg)
        return "Стол"

    def seating(self):
        p = self.p
        frame = self.finish("SupportFinish", "gs_frame_mat", "legmat")
        cushion = self.finish("SeatFinish", "gs_seat_mat")
        back = self.finish("BackFinish", "gs_back_mat", "gs_seat_mat")
        self.dims["SeatHeight"] = min(self.dims["Height"] * 0.87, p["gs_seat_height"])
        if p.get("seatnum_a"):
            n = min(p["seatnum_a"], 10)
            corner = bool(p.get("seatnum_b"))
            front = 0.58 if corner else 0
            self.block(0.03, 0.97, front, 0.96, 0.08, "SeatHeight * 0.74", frame)
            self.block(0.02, 0.98, 0.85, 1, "SeatHeight * 0.74", 1, back)
            for i in range(n):
                self.block(
                    0.07 + 0.86 * i / n,
                    0.066 + 0.86 * (i + 1) / n,
                    front,
                    0.85,
                    "SeatHeight * 0.74",
                    "SeatHeight",
                    cushion,
                )
            for x in (0, 0.93):
                self.block(x, x + 0.07, front, 0.95, 0.08, 0.91, back)
            if corner:
                self.block(0.71, 0.96, 0, front, 0.08, "SeatHeight", cushion)
                self.block(0.94, 1, 0, front, 0.08, 1, back)
            if not corner:
                self.legs(0.08, frame, 0.025, 0.06)
            else:
                for x, y in (
                    (0.05, 0.63),
                    (0.91, 0.63),
                    (0.05, 0.87),
                    (0.91, 0.87),
                    (0.76, 0.035),
                    (0.91, 0.035),
                ):
                    self.block(x, x + 0.03, y, y + 0.03, 0, 0.08, frame)
            return "Угловой диван" if corner else "Диван"
        if p.get("gs_chair_style_m") and p.get("gs_seat_thk") and self.dims["Width"] > 1000:
            for x, y, w, d in ((0, 0.7, 0.7, 0.3), (0.7, 0, 0.3, 1)):
                self.block(x, x + w, y, y + d, "SeatHeight * 0.86", "SeatHeight", cushion)
                for a in (x + 0.025, x + w - 0.07):
                    for b in (y + 0.025, y + d - 0.07):
                        self.block(a, a + 0.045, b, b + 0.045, 0, "SeatHeight * 0.86", frame)
            self.block(0, 0.96, 0.96, 1, "SeatHeight", 1, back)
            self.block(0.96, 1, 0, 1, "SeatHeight", 1, back)
            return "Угловая скамья"
        office = "rollmat" in p
        if office:
            self.oval(0.5, 0.5, 0.055, 0.055, 0.055, "SeatHeight * 0.85", frame)
            self.block(0.02, 0.98, 0.47, 0.53, 0.04, 0.08, frame)
            self.block(0.47, 0.53, 0.02, 0.98, 0.04, 0.08, frame)
            for x, y in ((0.05, 0.5), (0.95, 0.5), (0.5, 0.05), (0.5, 0.95)):
                self.oval(x, y, 0.05, 0.05, 0, 0.045, frame)
        else:
            self.legs("SeatHeight * 0.85", frame)
        self.block(0, 1, 0, 1, "SeatHeight * 0.85", "SeatHeight", cushion)
        for x in (0.035, 0.9):
            self.block(x, x + 0.065, 0.865, 0.965, "SeatHeight", 0.95, frame)
        self.block(0.015, 0.985, 0.885, 1, 0.65, 1, back)
        if p.get("gs_armrest") or "cushthk" in p:
            for x in (0, 0.91):
                self.block(x, x + 0.09, 0.12, 0.92, "SeatHeight", 0.72, frame)
        return "Кресло на опоре" if office else "Сиденье со спинкой"

    def bed(self):
        frame = self.finish("FrameFinish", "frmat", "gs_frame_mat")
        mattress = self.finish("MattressFinish", "mmat", "gs_matrace_mat")
        pillow = self.finish("PillowFinish", "pillow_mat", "mmat")
        bunk = self.dims["Height"] > self.p["gs_bed_height"] * 3
        self.legs(1 if bunk else 0.35, frame, 0.05, 0.02)
        for z in [0.22, 0.84] if bunk else [0.61]:
            self.block(0, 1, 0, 1, z - 0.17, z - 0.11, frame)
            self.block(0.025, 0.975, 0.02, 0.945, z - 0.11, z, mattress)
            for i in range(2 if self.dims["Width"] >= 1400 else 1):
                x = 0.27 + 0.46 * i if self.dims["Width"] >= 1400 else 0.5
                self.block(x - 0.2, x + 0.2, 0.74, 0.92, z, z + 0.07, pillow)
        self.block(0, 1, 0.95, 1, 0.3, 1, frame)
        if bunk:
            for x in (0.06, 0.9):
                self.block(x, x + 0.045, 0, 0.05, 0, 1.1, frame)
            for z in (0.14, 0.32, 0.50, 0.68, 0.86, 1.04):
                self.block(0.10, 0.9, 0, 0.04, z, z + 0.034, frame)
        return "Двухъярусная кровать" if bunk else "Кровать"

    def storage(self):
        p = self.p
        shell = self.finish("CaseFinish", "gs_cabinet_mat", "spmat", "matcabinet", "gs_frame_mat")
        front = self.finish(
            "FrontFinish", "gs_front_mat", "gs_door_mat", "gs_upper_mat", "gs_cabinet_mat", "matcabinet"
        )
        hardware = self.finish("HandleFinish", "gs_knob_mat", "handle_mat", "vpmat")
        if p.get("inumshelves"):
            shelf = self.finish("ShelfFinish", "shmat", "spmat")
            self.block(0, 1, 0.97, 1, 0, 1, shell)
            for x in (0, 0.97):
                self.block(x, x + 0.03, 0, 0.97, 0, 1, shell)
            n = min(18, p["inumshelves"] + 1)
            for j in range(n + 1):
                z = 0.98 * j / n
                self.block(0.03, 0.97, 0, 0.97, z, z + 0.02, shelf)
            if p.get("inumvertpanels"):
                self.block(0.49, 0.51, 0, 0.97, 0.02, 0.98, shell)
            return "Стеллаж"
        self.block(0, 1, 0.09, 1, 0, 1, shell)
        if "freezer_w" in p or "bfreezer" in p:
            if "freezer_w" in p:
                for x in (0, 0.5):
                    self.block(x + 0.005, x + 0.495, 0.045, 0.09, 0.04, 0.99, front)
                for x in (0.44, 0.53):
                    self.block(x, x + 0.025, -0.09, 0.045, 0.26, 0.7, hardware)
            else:
                for a, b in ((0.04, 0.71), (0.72, 0.995)):
                    self.block(0.005, 0.995, 0.045, 0.09, a, b, front)
                    self.block(0.07, 0.1, 0, 0.045, a + 0.06, b - 0.05, hardware)
            return "Двухдверный холодильник" if "freezer_w" in p else "Холодильник"
        n = min(p.get("drawer_num") or p.get("drawernum") or 1, 12)
        m = min(p.get("icupboarddoors") or 1, 6)
        for i in range(n):
            for j in range(m):
                x = (j + 0.5) / m
                self.block(
                    j / m + 0.005, (j + 1) / m - 0.005, 0.04, 0.09, i / n + 0.005, (i + 1) / n - 0.005, front
                )
                self.block(x - 0.09 / m, x + 0.09 / m, 0, 0.04, (i + 0.72) / n, (i + 0.8) / n, hardware)
        return "Корпусная мебель"

    def appliance(self):
        wash = "machineheight" in self.p
        shell = self.finish("CaseFinish", "matappliance", "b_mat")
        trim = self.finish("TrimFinish", "matdoorframe", "p_mat")
        glass = self.finish("GlassFinish", "matglass", "g_mat")
        self.block(0, 1, 0.08, 1, 0, 1 if wash else 0.97, shell)
        self.block(0.025, 0.975, 0.025, 0.08, 0.79, 0.94, trim)
        if wash:
            self.oval(0.5, 0.43, 0.365, 0.255, 0.035, 0.08, trim, True)
            self.oval(0.5, 0.43, 0.285, 0.205, 0, 0.035, glass, True)
            return "Стиральная машина"
        self.block(0.045, 0.955, 0.02, 0.08, 0.09, 0.73, trim)
        self.block(0.1, 0.9, 0, 0.02, 0.18, 0.63, glass)
        self.block(0.12, 0.88, -0.08, 0.04, 0.65, 0.69, trim)
        for x in (0.25, 0.75):
            for y in (0.28, 0.75):
                self.oval(x, y, 0.16, 0.16, 0.97, 1, trim)
        return "Плита"

    def plumbing(self):
        p = self.p
        code = p["ifc_predefinedtype"]
        ceramic = self.finish(
            "BodyFinish",
            "gs_bowl_mat",
            "gs_basin_mat",
            "gs_tub_mat",
            "gs_tub_inside_mat",
            "gs_sink_mat",
            "mattray",
            "gs_cabinet_mat",
        )
        trim = self.finish(
            "TrimFinish", "gs_tap_mat", "gs_drain_mat", "gs_con_mat", "gs_knob_mat", "matframe"
        )
        if code in (2, 8, 10):
            # Layered elliptical sections for pedestal, bowl and seat.
            seat = self.finish("SeatFinish", "matseatcover", "gs_bowl_mat")
            urinal = code == 8
            self.oval(0.5, 0.65, 0.31, 0.34, 0.35 if p.get("igrabbars") else 0, 0.51, ceramic)
            self.oval(0.5, 0.51, 0.42, 0.46, 0.43, 0.69, ceramic)
            self.oval(0.5, 0.5, 0.5, 0.5, 0.64, 0.89 if not urinal else 0.74, ceramic)
            if urinal:
                self.block(0.09, 0.91, 0.85, 1, 0.4, 1, ceramic)
                self.oval(0.5, 0.4, 0.32, 0.28, 0.74, 0.755, trim)
            else:
                self.oval(0.5, 0.39, 0.45, 0.38, 0.89, 0.95, seat)
                if p.get("blid"):
                    self.oval(0.5, 0.39, 0.455, 0.385, 0.95, 1, seat)
                else:
                    self.oval(0.5, 0.39, 0.31, 0.28, 0.95, 1, trim)
            if (
                code == 10
                and p.get("iflushtype") == 1
                and all(p.get(k) for k in ("cisternwidth", "cisterndepth", "cisternheight"))
            ):
                tank = self.finish("TankFinish", "gs_tank_mat", "gs_bowl_mat")
                self.dims.update(
                    TankWidth=p["cisternwidth"], TankDepth=p["cisterndepth"], TankHeight=p["cisternheight"]
                )
                self.block(0.23, 0.77, 0.71, 0.99, 0.47, 1, ceramic)
                if p.get("icornercisterntype"):
                    self.forms.append(
                        {
                            "profile": [
                                ["-TankWidth / 2", "Depth / 2 - TankDepth / 2"],
                                [0, "Depth / 2 - TankDepth"],
                                ["TankWidth / 2", "Depth / 2 - TankDepth / 2"],
                                [0, "Depth / 2"],
                            ],
                            "from": "Height",
                            "to": "Height + TankHeight",
                            "material": tank,
                        }
                    )
                else:
                    self.block(
                        "-TankWidth / 2",
                        "TankWidth / 2",
                        "Depth / 2 - TankDepth",
                        1,
                        "Height",
                        "Height + TankHeight",
                        tank,
                    )
                    self.block(
                        "-TankWidth / 2",
                        "TankWidth / 2",
                        "Depth / 2 - TankDepth",
                        1,
                        "Height + TankHeight",
                        "Height + TankHeight + TankHeight / 30",
                        seat,
                    )
            if code == 10 and p.get("igrabbars"):
                rail = self.finish("RailFinish", "matgrabbar", "gs_con_mat")
                self.dims.update(
                    RailHeight=p.get("rearsidegb_distfromfloor") or 900,
                    RailLength=p.get("sgb_length") or 900,
                    RailOffset=p.get("sgb_dist") or 300,
                    RailSize=p.get("gripbardiameter") or 30,
                )
                # The plan extent includes the accessible approach and supports.
                # Only use it to size the rail on unrotated installations.
                end = p.get("daxisfromwall") or self.dims["RailOffset"] + self.dims["RailSize"]
                self.dims["SideClearance"] = end
                if self.item["angle"] == 0 and not self.item["mirrored"]:
                    span = self.item["anchor"][1] - self.item["footprint"][1]
                    if self.dims["RailLength"] < span < 2 * self.dims["RailLength"]:
                        self.dims["RailLength"] = span
                self.block(
                    "-RailOffset", "SideClearance", 0.94, 1, "RailHeight", "RailHeight + RailSize", rail
                )
                for x in ("-RailOffset - RailSize", "RailOffset"):
                    self.block(
                        x,
                        x + " + RailSize",
                        "Depth / 2 - RailLength",
                        1,
                        "RailHeight",
                        "RailHeight + RailSize",
                        rail,
                    )
                    self.block(
                        x,
                        x + " + RailSize",
                        "Depth / 2 - RailLength",
                        "Depth / 2 - RailLength + RailSize",
                        "Height * 0.4",
                        "RailHeight",
                        rail,
                    )
                return "Унитаз с поручнями"
            if code == 10 and p.get("icornercisterntype"):
                return "Угловой унитаз"
            return {2: "Биде", 8: "Писсуар", 10: "Унитаз"}[code]
        if code == 4 and "icabintype" in p:
            glass = self.finish("GlassFinish", "matglass")
            self.block(0, 1, 0, 1, 0, 0.075, ceramic)
            for x in (0, 0.975):
                for y in (0, 0.975):
                    self.block(x, x + 0.025, y, y + 0.025, 0.075, 1, trim)
                self.block(x + 0.008, x + 0.017, 0.025, 0.975, 0.08, 0.99, glass)
            self.block(0.025, 0.975, 0, 0.025, 0.075, 0.99, glass)
            self.block(0.025, 0.975, 0.98, 1, 0.075, 0.99, glass)
            for y in (0, 0.975):
                self.block(0.025, 0.975, y, y + 0.025, 0.98, 1, trim)
            return "Душевая кабина"
        if code == 1 and p.get("gs_bathtub_form_m"):
            feet = self.finish("FeetFinish", "gs_leg_mat", "footing_mat")
            self.legs(0.26, feet, 0.055, 0.22)
            self.oval(0.5, 0.5, 0.38, 0.38, 0.23, 0.55, ceramic)
            self.oval(0.5, 0.5, 0.46, 0.46, 0.52, 0.9, ceramic)
            self.rim(
                [
                    (0.5 + 0.5 * math.cos(i * math.tau / 24), 0.5 + 0.5 * math.sin(i * math.tau / 24))
                    for i in range(24)
                ],
                0.89,
                ceramic,
            )
            return "Отдельностоящая ванна"
        if code == 1 and p.get("dep"):
            points = [(0, 1), (0, 0), (0.46, 0), (0.62, 0.06), (0.81, 0.19), (0.94, 0.38), (1, 0.54), (1, 1)]
            self.rim(points, 0.10, ceramic)
            self.oval(0.4, 0.6, 0.03, 0.03, 0.1, 0.11, trim)
            if p.get("tapheight"):
                self.block(0.08, 0.14, 0.91, 0.98, 1, "Height + 75", trim)
                self.block(0.08, 0.14, 0.76, 0.98, "Height + 75", "Height + 95", trim)
            return "Угловая ванна"
        cabinet = "gs_cabinet_mat" in p
        if cabinet:
            self.block(0.025, 0.975, 0.04, 0.98, 0, 0.85, ceramic)
            for x in (0.035, 0.505):
                self.block(x, x + 0.46, 0, 0.04, 0.07, 0.82, ceramic)
                self.block(x + 0.17, x + 0.29, 0, 0.018, 0.7, 0.74, trim)
        # Recessed tray with four rim sections and drain, open at the top.
        base = 0.85 if cabinet else 0
        lip = 0.89 if cabinet else 0.25
        self.block(0, 1, 0, 1, base, lip, ceramic)
        for x in (0, 0.925):
            self.block(x, x + 0.075, 0, 1, lip, 1, ceramic)
        for y in (0, 0.89):
            self.block(0.075, 0.925, y, y + 0.11, lip, 1, ceramic)
        if code in (5, 9) and self.dims["Width"] > self.dims["Depth"] * 1.95:
            self.block(0.465, 0.535, 0.11, 0.89, lip, 1, ceramic)
            drains = [0.28, 0.72]
        else:
            drains = [0.5]
        for x in drains:
            self.oval(x, 0.62, 0.03, 0.044, lip, lip + 0.025, trim)
        if (p.get("tapheight") or p.get("itapgroup")) and code in (1, 9) and len(drains) == 1:
            self.block(0.465, 0.535, 0.9, 0.98, 1, "Height + 75", trim)
            self.block(0.47, 0.53, 0.73, 0.98, "Height + 75", "Height + 95", trim)
        if cabinet:
            return "Умывальник с тумбой"
        if code == 9 and len(drains) == 2:
            return "Двойной умывальник"
        return {1: "Ванна", 4: "Душевой поддон", 5: "Мойка", 9: "Умывальник"}[code]

    def assemble(self):
        p = self.p
        if p.get("ifc_subtype") == 33 and p.get("ifc_predefinedtype") in (1, 2, 4, 5, 8, 9, 10):
            return "plumbing", self.plumbing()
        if "machineheight" in p or "cooktoptype_m" in p:
            return "generic", self.appliance()
        if p.get("gs_bed_height"):
            return "furniture", self.bed()
        if p.get("gs_seat_height") and "gs_seat_mat" in p:
            return "furniture", self.seating()
        if "gs_top_mat" in p and "gs_leg_mat" in p:
            return "furniture", self.table()
        if any(
            k in p
            for k in ("drawer_num", "icupboarddoors", "inumshelves", "cabinetheight", "freezer_w", "bfreezer")
        ):
            category = "generic" if "freezer_w" in p or "bfreezer" in p else "casework"
            return category, self.storage()
        return None


def build(registry, item, model):
    p = model["parts"][item["part"]]["parameters"]
    assembly = Assembly(item, p, model["surfaces"])
    result = assembly.assemble()
    if result:
        category, label = result
        item.update(conversion="parametric-approximation", category=category, design=label)
    else:
        category, label = "generic", "Габарит"
        assembly.block(0, 1, 0, 1, 0, 1, None)
        item.update(conversion="size-proxy", reason="no known structural descriptors")
    registry.register(item, category, "PLN · " + label, assembly.dims, assembly.forms)
