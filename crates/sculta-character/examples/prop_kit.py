"""Rebuild an interactive workshop and reusable scenery with the local props CLI."""

import json
from math import cos, degrees, exp, sin, tau
from pathlib import Path
import subprocess
import sys


def material(name, color, metal=0.0, rough=0.56, emission=None):
    rgb = ",".join(f"{n / 255:.5f}" for n in bytes.fromhex(color))
    glow = f",emissive=({emission})" if emission else ""
    return f'mat("{name}",color=({rgb}),metallic={metal},roughness={rough}{glow})'


gold = material("PolishedBrass", "ffd67b", 0.46, 0.24)
brass = material("HammeredBrass", "d59443", 0.38, 0.35)
dark = material("Patina", "264654", 0.4, 0.44)
ink = material("Midnight", "102337", 0.24, 0.35)
lake = material("Enamel", "157881", 0.23, 0.21)
aqua = material("Opal", "9bfdec", 0.14, 0.22, "0.18,0.55,0.44")
fire = material("Honey", "ffc45b", 0.05, 0.27, "0.82,0.36,0.05")
oak = material("Oak", "91512d")
bark = material("Bark", "553127")
cut = material("Sapwood", "da9855")
stone = material("Stone", "808485")
moss = material("Moss", "668448")
origin = (0, 0, 0)


class Piece:
    """Convert stage coordinates to Pipe. Each line becomes part of one rigid mesh."""

    def __init__(self):
        self.lines = []

    def add(self, shape, finish, x=0, y=0, z=0, rot=None):
        turn = f" | rot({rot})" if rot else ""
        self.lines.append(
            f"p{len(self.lines)} = {shape}{turn} | move({x:.6f},{-z:.6f},{y:.6f}) | {finish}"
        )

    def rim(self, radius, tube, finish, z=0, y=0, face=True, sides=48):
        self.add(
            f"torus({radius},{tube},segs={sides},rings=8)",
            finish,
            0,
            y,
            z,
            "90,0,0" if face else None,
        )

    def gem(self, radius, finish, x, y, z):
        self.add(f"icosphere({radius},subdiv=1)", finish, x, y, z)

    def part(self, name, parent=None, pivot=origin, **extra):
        part = dict(name=name, pipe="\n".join(self.lines), pivot=pivot, **extra)
        if parent:
            part["parent"] = parent
        return part


def track(name, values):
    return dict(
        node=name, path="rotation", keys=[[t, 0, 0, angle] for t, angle in values]
    )


def bell():
    mount, shell, seal, striker = Piece(), Piece(), Piece(), Piece()
    mount.rim(0.132, 0.034, gold)
    mount.add("cyl(0.034,0.17,segs=16)", dark, 0, 0.22)
    mount.gem(0.067, gold, 0, 0.32, 0)
    # Closed inner and outer profiles leave a real hollow mouth.
    profile = [
        (0.052, -0.06),
        (0.145, -0.16),
        (0.17, -0.21),
        (0.34, -0.26),
        (0.45, -0.36),
        (0.516, -0.49),
        (0.545, -0.78),
        (0.61, -1.17),
        (0.69, -1.36),
        (0.899, -1.59),
        (0.905, -1.66),
        (0.83, -1.66),
        (0.632, -1.38),
        (0.525, -1.17),
        (0.435, -0.51),
        (0.32, -0.36),
        (0.052, -0.29),
        (0.052, -0.06),
    ]
    shell.add(f"revolve({profile},segs=64)", brass)
    shell.add("pipe(0.537,0.485,0.108,segs=64)", lake, 0, -0.54)
    for radius, y, width in [
        (0.17, -0.21, 0.032),
        (0.52, -0.484, 0.024),
        (0.537, -0.6, 0.024),
        (0.612, -1.17, 0.021),
        (0.69, -1.36, 0.021),
        (0.9, -1.645, 0.042),
    ]:
        shell.rim(radius, width, gold, y=y, face=False)
    for i in range(24):
        a = tau * i / 24
        shell.gem(
            0.038, aqua if i % 3 == 0 else gold, 0.79 * sin(a), -1.48, 0.79 * cos(a)
        )
    seal.add("cyl(0.345,0.08,segs=48)", ink, rot="90,0,0")
    seal.rim(0.35, 0.029, gold, 0.026)
    seal.rim(0.305, 0.012, lake, 0.043)
    for i in range(8):
        a = tau * i / 8
        seal.add(
            "cone(0.048,0,0.17,segs=5)",
            gold,
            0.187 * sin(a),
            0.187 * cos(a),
            0.052,
            f"0,{degrees(a)},0",
        )
    seal.gem(0.107, aqua, 0, 0, 0.056)
    striker.add("cyl(0.03,1.08,segs=16)", dark, 0, -0.53)
    striker.add("sphere(0.144,segs=24)", gold, 0, -1.06)
    striker.add("cone(0,0.08,0.19,segs=6)", aqua, 0, -1.27)
    parts = [
        mount.part("yoke", pivot=(0, 1.01, 0)),
        shell.part("bell", "yoke"),
        seal.part("seal", "bell", (0, -0.90, 0.604)),
        striker.part("clapper", "bell", (0, -0.83, 0)),
    ]

    # Damped pendulums with independent phase and a smooth return to rest.
    def swing(amplitude, frequency):
        return [
            (
                i / 60,
                round(
                    amplitude
                    * sin(frequency * i / 60)
                    * exp(-2 * i / 60)
                    * (1 - (i / 120) ** 4),
                    5,
                ),
            )
            for i in range(121)
        ]

    ring = dict(
        name="ring",
        duration=2,
        tracks=[track("bell", swing(27, 10)), track("clapper", swing(-32, 14))],
        events=[dict(at=0.11, name="chime")],
    )
    return dict(
        name="Bell",
        parts=parts,
        motions=[ring],
        sockets=[dict(name="mount", parent="yoke", position=[0, 0.32, 0])],
    )


def astrolabe():
    base, outer, inner, hand, target = [Piece() for _ in range(5)]
    base.add("cyl(1.078,0.16,segs=64)", ink, rot="90,0,0")
    for r, w, mat in [
        (1.07, 0.055, brass),
        (0.98, 0.012, gold),
        (0.77, 0.012, lake),
        (0.58, 0.015, brass),
        (0.24, 0.021, gold),
    ]:
        base.rim(r, w, mat, 0.081)
    outer.rim(1.265, 0.026, gold)
    inner.rim(1.172, 0.027, brass, 0.025)
    for i in range(48):
        a = i * tau / 48
        big = i % 4 == 0
        base.add(
            f"box(0.018,0.024,{0.136 if big else 0.07})",
            gold if big else brass,
            0.885 * sin(a),
            0.885 * cos(a),
            0.092,
            f"0,{degrees(a)},0",
        )
        if big:
            outer.gem(
                0.057, aqua if i % 12 == 0 else brass, 1.265 * sin(a), 1.265 * cos(a), 0
            )
            inner.gem(0.037, aqua, 1.172 * sin(a), 1.172 * cos(a), 0.043)
            base.add(
                "cone(0.095,0,0.33,segs=4)",
                lake if i % 8 else brass,
                0.412 * sin(a),
                0.412 * cos(a),
                0.09,
                f"0,{degrees(a)},0",
            )
    hand.add("cone(0.065,0.02,0.84,segs=8)", aqua, 0, 0.44, 0.185)
    hand.add("cone(0.104,0,0.258,segs=5)", gold, 0, 0.898, 0.185)
    hand.add("cone(0,0.057,0.42,segs=6)", brass, 0, -0.23, 0.185)
    hand.rim(0.146, 0.028, gold, 0.238)
    hand.gem(0.133, aqua, 0, 0, 0.25)
    target.add("cone(0,0.105,0.166,segs=4)", fire, 0, 1.139, 0.16)
    parts = [
        base.part("frame"),
        outer.part("outer_ring", "frame"),
        inner.part("inner_ring", "frame"),
        hand.part("pointer", "frame"),
        target.part("target", "frame"),
    ]
    tracks = [
        track(n, [(0, 0), (0.1, 0.48 * v), (0.24, 1.04 * v), (0.36, v)])
        for n, v in [("outer_ring", -90), ("inner_ring", 45), ("pointer", -90)]
    ]
    return dict(
        name="Astrolabe",
        parts=parts,
        motions=[
            dict(
                name="turn",
                duration=0.36,
                tracks=tracks,
                events=[dict(name="detent", at=0.24)],
            )
        ],
    )


def lantern():
    lamp = Piece()
    lamp.add("box(0.58,0.58,0.21)", dark, 0, 0.105)
    lamp.add("cone(0.295,0.195,0.36,segs=8)", stone, 0, 0.39)
    lamp.add("cyl(0.129,0.065,segs=12)", brass, 0, 0.59)
    lamp.add("cyl(0.067,0.38,segs=10)", bark, 0, 0.78)
    lamp.add("cone(0.1,0.248,0.088,segs=8)", dark, 0, 0.974)
    lamp.add("cyl(0.22,0.038,segs=8)", gold, 0, 1.018)
    lamp.add("cyl(0.178,0.37,segs=8)", fire, 0, 1.219)
    for i in range(8):
        a = tau * i / 8
        lamp.add("cyl(0.016,0.409,segs=6)", dark, 0.18 * sin(a), 1.212, 0.18 * cos(a))
    lamp.add("cyl(0.232,0.038,segs=8)", gold, 0, 1.408)
    lamp.add("cone(0.306,0.067,0.20,segs=8)", lake, 0, 1.528)
    lamp.add("cone(0.088,0.029,0.131,segs=8)", brass, 0, 1.678)
    lamp.gem(0.044, gold, 0, 1.75, 0)
    return dict(
        name="IronwoodLantern",
        parts=[lamp.part("lamp", collision="cylinder")],
        sockets=[dict(name="light", parent="lamp", position=[0, 1.22, 0])],
        lod_ratio=0.38,
    )


def cart():
    body, wheel = Piece(), Piece()
    body.add("box(1.46,2.46,0.17)", oak, 0, 0.68)
    for sign in (-1, 1):
        body.add("box(0.125,4.15,0.124)", bark, 0.61 * sign, 0.58, 0.64)
        for z in (-0.92, 0.92):
            body.add("box(0.12,0.13,1.05)", dark, sign * 0.679, 1.116, z)
    for i in range(5):
        x, y, length = (
            (i % 3 - 1) * 0.402 + (0.20 if i >= 3 else 0),
            0.967 + i // 3 * 0.36,
            2.71 + i % 3 * 0.084,
        )
        body.add(f"cyl(0.20,{length},segs=12)", bark, x, y, 0, "90,0,0")
        for sign in (-1, 1):
            body.add("cyl(0.186,0.017,segs=12)", cut, x, y, sign * length / 2, "90,0,0")
            body.add(
                "pipe(0.12,0.103,0.019,segs=12)", oak, x, y, sign * length / 2, "90,0,0"
            )
    wheel.add("pipe(0.536,0.431,0.135,segs=24)", oak, rot="0,90,0")
    wheel.add("pipe(0.554,0.531,0.143,segs=24)", dark, rot="0,90,0")
    for i in range(4):
        wheel.add("box(0.074,0.067,0.91)", cut, rot=f"{i * 45},0,0")
    wheel.add("cyl(0.142,0.23,segs=12)", brass, rot="0,90,0")
    wheel.add("cyl(0.092,0.254,segs=8)", dark, rot="0,90,0")
    parts = [body.part("wagon", collision="box")]
    for side, x in [("left", 0.85), ("right", -0.85)]:
        for end, z in [("front", 0.92), ("back", -0.92)]:
            parts.append(wheel.part(f"{side}_{end}", "wagon", (x, 0.554, z)))
    return dict(
        name="OakCart",
        parts=parts,
        lod_ratio=0.5,
        sockets=[dict(name="hitch", parent="wagon", position=[0, 0.58, 2.7])],
    )


def root():
    wood = Piece()
    wood.add(
        "tube([(-1.25,0,0.05),(-0.67,0,0.32),(0.12,0.12,0.41),"
        "(0.53,0.32,0.21),(1.32,0.31,0)],r=0.226)",
        bark,
    )
    wood.add("tube([(-0.31,0,0.4),(0.07,-0.38,0.24),(0.91,-0.74,-0.04)],r=0.135)", oak)
    for i in range(5):
        wood.add(
            "icosphere(1,subdiv=1) | scale(0.22,0.17,0.072)",
            moss,
            -0.66 + 0.185 * i,
            0.526 + 0.033 * i,
            -0.03 * i,
        )
    for i in range(3):
        wood.add(
            "icosphere(1,subdiv=1) | scale(0.112,0.136,0.035)",
            brass,
            -0.8 + 0.133 * i,
            0.32 + 0.056 * i,
            0.198,
        )
    return dict(
        name="GroveRoot",
        parts=[wood.part("wood", collision="box")],
        lod_ratio=0.4,
        sockets=[dict(name="perch", parent="wood", position=[0, 0.72, -0.12])],
    )


def kit():
    path = lantern()
    path["name"] = "LanternWalk"
    path["placements"] = [
        dict(name=f"post{i}", position=[(-1) ** i * 2.5, 0, -4 * (i // 2)])
        for i in range(24)
    ]
    return [bell(), astrolabe(), lantern(), cart(), root(), path]


if __name__ == "__main__":
    tool, out = (Path(p).resolve() for p in sys.argv[1:3])
    out.mkdir(exist_ok=True, parents=True)
    jobs = [dict(job, glb=str(out / (job["name"] + ".glb"))) for job in kit()]
    run = subprocess.run(
        [tool, "props", "--root", out],
        input=json.dumps(dict(jobs=jobs)),
        text=True,
        capture_output=True,
    )
    if run.returncode:
        raise SystemExit(run.stdout + run.stderr)
    for item in json.loads(run.stdout)["jobs"]:
        print(
            item["prop"]["name"],
            "cached" if item["cached"] else "built",
            [info["stored_triangles"] for info in item["files"]],
            "stored triangles per LOD",
        )
