#!/usr/bin/env python3
"""Makes crates/ripgrip-db/assets/world.bin, the background of the map view.

The outlines and cities are from Natural Earth (https://www.naturalearthdata.com), which is in the
public domain. Put these files of https://github.com/nvkelso/natural-earth-vector (folder geojson)
into a folder, and give it as the argument:

    ne_10m_land  ne_10m_lakes  ne_10m_admin_0_boundary_lines_land  ne_10m_populated_places

The outlines come without most of their points, as nobody sees a bay of 500 metres here, and they
would be ten times as large. `crates/ripgrip-db/src/map/world.rs` reads the result and explains it.
"""

import json
import sys
from pathlib import Path

# In degrees. One of them is 111 km at the equator.
TOLERANCE = 0.005
LAKE_TOLERANCE = 0.01
SMALLEST_LAKE = 0.15
STEPS_PER_DEGREE = 1000

# Besides English, in the order of `LANGUAGES` in world.rs.
LANGUAGES = ["ko", "ja", "zh", "de", "es", "fr"]

OUTPUT = Path(__file__).parent.parent / "crates/ripgrip-db/assets/world.bin"


def features(folder, name):
    return json.loads((folder / f"{name}.geojson").read_text())["features"]


def lines(folder, name):
    """Holes are rings like any other, as the app fills what an odd number of rings is around."""
    for feature in features(folder, name):
        shape = feature["geometry"]
        match shape["type"]:
            case "LineString":
                yield shape["coordinates"]
            case "Polygon" | "MultiLineString":
                yield from shape["coordinates"]
            case "MultiPolygon":
                for polygon in shape["coordinates"]:
                    yield from polygon


def simplify(points, tolerance):
    """Douglas-Peucker: leaves out the points that are closer than this to the line without them."""
    keep = {0, len(points) - 1}
    parts = [(0, len(points) - 1)]
    while parts:
        first, last = parts.pop()
        (ax, ay), (bx, by) = points[first][:2], points[last][:2]
        dx, dy = bx - ax, by - ay
        length = dx * dx + dy * dy
        farthest, distance = None, tolerance**2
        for index in range(first + 1, last):
            px, py = points[index][0] - ax, points[index][1] - ay
            along = max(0, min(1, (px * dx + py * dy) / length)) if length else 0
            away = (px - along * dx) ** 2 + (py - along * dy) ** 2
            if away > distance:
                farthest, distance = index, away
        if farthest is not None:
            keep.add(farthest)
            parts += [(first, farthest), (farthest, last)]
    return [points[index] for index in sorted(keep)]


def number(value):
    """Seven bits in each byte, and the sign in the lowest one."""
    value = value * 2 if value >= 0 else -value * 2 - 1
    out = bytearray()
    while value > 127:
        out.append(value & 127 | 128)
        value >>= 7
    out.append(value)
    return out


def text(value):
    data = value.encode()
    return number(len(data)) + data


def steps(degrees):
    return round(degrees * STEPS_PER_DEGREE)


def outlines(all_points, tolerance, is_ring):
    out, count = bytearray(), 0
    for points in all_points:
        points = [(steps(x), steps(y)) for x, y, *_ in simplify(points, tolerance)]
        if is_ring:
            points.pop()
        if len(points) < (3 if is_ring else 2):
            continue
        count += 1
        out += number(len(points))
        x = y = 0
        for next_x, next_y in points:
            out += number(next_x - x) + number(next_y - y)
            x, y = next_x, next_y
    return number(count) + out


def is_large(ring):
    return any(max(axis) - min(axis) >= SMALLEST_LAKE for axis in list(zip(*ring))[:2])


def cities(folder):
    found = []
    for feature in features(folder, "ne_10m_populated_places"):
        about = {key.lower(): value for key, value in feature["properties"].items()}
        x, y = feature["geometry"]["coordinates"][:2]
        name = about["name"]
        # Most names are the same in several languages, so only the others take room.
        others = [other if other != name else "" for other in (about[f"name_{code}"] or "" for code in LANGUAGES)]
        found.append((about["min_zoom"], -about["pop_max"], name, others, x, y))
    out = number(len(found))
    for zoom, _, name, others, x, y in sorted(found):
        out += number(round(zoom * 10)) + number(steps(x)) + number(steps(y)) + b"".join(map(text, [name, *others]))
    return out


def main():
    folder = Path(sys.argv[1])
    lakes = filter(is_large, lines(folder, "ne_10m_lakes"))
    out = outlines(lines(folder, "ne_10m_land"), TOLERANCE, True)
    out += outlines(lakes, LAKE_TOLERANCE, True)
    out += outlines(lines(folder, "ne_10m_admin_0_boundary_lines_land"), TOLERANCE, False)
    out += cities(folder)
    OUTPUT.write_bytes(out)
    print(f"{OUTPUT}: {len(out) // 1024} KB")


main()
