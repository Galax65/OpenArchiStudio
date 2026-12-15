"""Read only project-side numeric descriptors and links. No library lookup."""

import math
import struct
import uuid
from collections import Counter

from rof import check, num


# Only the dimensional, ratio and surface fields consumed by the generators.
LENGTHS = {
    "a",
    "b",
    "zzyzx",
    "ifc_liningdepth",
    "ifc_liningthickness",
    "ifc_mullionthickness",
    "ifc_transomthickness",
    "gs_mullion_w",
    "gs_frame_thk",
    "gs_frame_width",
    "gs_leaf_thk",
    "gs_glass_thk",
    "gs_rebate_width",
}
RATIOS = {f"ifc_{order}{axis}offset" for order in ("first", "second") for axis in ("mullion", "transom")}
LENGTHS.update(
    """ac_bottomlevel ac_toplevel fullheight cabinetdepth cabinetheight bowlwidth bowldepth
bowlheight gs_seat_height cushionheight gs_bed_height gs_table_thickness thicktabletop legwidth
legthickness widthoverhang gs_leg_width freh freezer_w seatbaseheight sidedepth_a sidedepth_b
sidelength_b machineheight ac_leaf_height gs_shoulderheight gs_shoulder_h ifc_transomoffset ifc_casingdepth ifc_casingthickness
cisternwidth cisterndepth cisternheight rearsidegb_distfromfloor gripbardiameter sgb_dist sgb_length tapheight h_stand hcountertop frontheightfrombottom dep daxisfromwall leg_height temp_aa
            gs_seat_thk gs_transom_height
ms_slidingwidth gs_leaf_panel_width ac_leaf_width gs_sash_width gs_sash_thk drawerthk shelfthk""".split()
)
COUNTS = set(
    """ifc_subtype ifc_predefinedtype numleg gs_chair_style_m itapgroup gs_bathtub_form_m itypetableend iflushtype icornercisterntype gs_origocentered bsemicirculararchtop
gs_masonry_arch_int gs_res seatnum_a seatnum_b iframetype ibedtype gs_armrest bbackrest drawer_num
icupboarddoors drawernum shelfnum inumshelves inumvertpanels bfreezer cooktoptype_m itablecode
gs_tabletop_style_m gs_blaundrystorage igrabbars bseat blid icabintype shelf_num numdrawers""".split()
)
FINISHES = set(
    """gs_frame_mat gs_glass_mat gs_leaf_mat gs_sash_mat gs_leaf_glass_mat gs_seat_mat
gs_back_mat gs_leg_mat gs_bowl_mat matseatcover gs_tank_mat gs_basin_mat gs_tap_mat gs_sink_mat
gs_tub_mat gs_tub_inside_mat gs_tub_outside_mat mattray matframe matglass matappliance matdoorframe
gs_front_mat gs_cabinet_mat gs_knob_mat gs_upper_mat gs_drawer_mat gs_door_mat count_mat matcabinet
gs_top_mat mmat hbmat frmat gs_matrace_mat pillow_mat legmat spmat shmat vpmat b_mat p_mat g_mat
handle_mat gs_con_mat gs_drain_mat matgrabbar fmat matcontrolpanel rollmat""".split()
)


def descriptors(v):
    count = num(v, 57)
    base = 57
    end = base + 16 + 72 * count
    check(count <= 8192 and end <= len(v), "parameter table")
    values = {}
    for index in range(count):
        off = 97 + index * 72
        name = v[off : off + 32].split(b"\0", 1)[0].lower()
        if not name.isascii():
            continue
        name = name.decode("ascii")
        code = num(v, off - 24, 2)
        if name in ("ifc_windowpanel", "ifc_doorpanel"):
            rows, cols = struct.unpack_from("<II", v, off - 20)
            start, size, padding = struct.unpack_from("<III", v, off + 32)
            start += base
            if (
                code != 2
                or v[off - 22] != 1
                or not 1 <= rows <= 32
                or cols != 4
                or start < end
                or size != rows * 32 + padding
                or start + size > len(v)
            ):
                continue
            # Keep rows as project data. The two tables have different semantics.
            panels = [struct.unpack_from("<4d", v, start + j * 32) for j in range(rows)]
            if all(math.isfinite(x) and abs(x) < 1e5 for row in panels for x in row):
                # The door depth is in metres. The other fields are ratios or codes.
                if name == "ifc_doorpanel":
                    panels = [(round(depth * 1000, 5), width, op, side) for depth, width, op, side in panels]
                values[name] = tuple(panels)
            continue
        if v[off - 22]:
            continue
        if code in (0, 13) and name in COUNTS:
            values[name] = num(v, off - 8)
        elif code == 9 and name in FINISHES:
            values[name] = num(v, off - 8)
        elif code in (2, 4) and name == "gs_list_glassarea":
            area = struct.unpack_from("<d", v, off - 8)[0]
            if 0 < area < 1e4:
                values["glass_area_mm2"] = round(area * 1e6, 3)
        elif (code == 2 and name in LENGTHS) or (code == 4 and name in RATIOS):
            value = struct.unpack_from("<d", v, off - 8)[0]
            if math.isfinite(value) and 0 <= value < 1e5:
                values[name] = round(value * 1000, 5) if code == 2 else value
    return values


def catalogue(groups, objects, many):
    """Classify occurrences by the relationship to the owner, never the part name."""
    owners = {}
    for kind in ("window", "door", "object"):
        for key in groups[kind]:
            v = objects[key]
            for ref in many(v, "part"):
                owners.setdefault(id(ref), []).append((kind, key, v))
    parts, rows, cache = {}, {}, {}
    for key in groups["part"]:
        ref = objects[key]
        owner = owners.get(id(ref), [])
        status = "unresolved"
        if len(owner) == 1:
            kind, guid, v = owner[0]
            if kind in ("window", "door"):
                status = kind
            elif many(v, "master"):
                status = "master-detail"
            elif many(v, "stair") or any(
                many(parent, "stair")
                for role in ("tread", "riser", "stair-member", "stair-plate")
                for parent in many(v, role)
            ):
                status = "stair-detail"
            elif many(v, "marker"):
                status = "annotation"
            elif many(v, "database"):
                status = "unresolved-placement"
        params = many(ref, "params")
        fields = {}
        if len(params) == 1:
            record = params[0]
            if id(record) not in cache:
                cache[id(record)] = descriptors(record)
            fields = cache[id(record)]
        # Deduplicate equivalent descriptor sets without treating a GUID as a shape.
        source = str(uuid.UUID(bytes_le=ref[51:67]))
        variant = (source, tuple(sorted(fields.items())))
        if variant not in parts:
            parts[variant] = dict(id=str(len(parts) + 1), guid=source, parameters=fields)
        row = dict(reference=str(uuid.UUID(bytes_le=key)), part=parts[variant]["id"], role=status)
        if len(owner) == 1:
            row["owner"] = str(uuid.UUID(bytes_le=guid))
        rows[id(ref)] = row
    return ({p["id"]: p for p in parts.values()}, rows)


def summary(model):
    items = model["items"]
    return dict(
        references=len(model["occurrences"]),
        sources=len({v["guid"] for v in model["parts"].values()}),
        roles=dict(Counter(row["role"] for row in model["occurrences"])),
        conversions=dict(Counter(v["conversion"] for v in items if "conversion" in v)),
        unplaced_types=len(
            {r["family_type"] for r in model["occurrences"] if r.get("conversion") == "unplaced-size"}
        ),
        native_families=dict(Counter(v["family"] for v in items if "family" in v)),
    )
