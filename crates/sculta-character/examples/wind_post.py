"""Build a standalone six-second GLB with only the local CLI and Python's stdlib."""
import json
import math
from pathlib import Path
import random
import subprocess
import sys

TOOL = Path(sys.argv[1]).resolve()
OUT = Path(sys.argv[2]).resolve()
OUT.mkdir(exist_ok=True, parents=True)


def build(name, command="asset", **request):
    path = OUT / (name + ".glb")
    job = dict(request, glb=str(path))
    if command == "cutscene":
        job["name"] = name
    proc = subprocess.run([TOOL, command, "--root", OUT], input=json.dumps(job),
                          text=True, capture_output=True)
    if proc.returncode:
        raise SystemExit(f"{name}: {proc.stdout} {proc.stderr}")
    report = json.loads(proc.stdout)
    print(name, report["file"]["bytes"], report.get("clips", []),
          report.get("binding", {}).get("weak_influences", []))
    return str(path)


def rotation(node, *keys):
    return dict(node=node, path="rotation", keys=keys)


def point(at, x, y, z, yaw=0, tilt=0):
    return dict(at=at, position=[x, y, z], rotation=[0, yaw, tilt])


# Coordinates here use the GLB stage convention. Convert to Z up for Sculta.
parts = []


def part(shape, color, pos, scale=(1, 1, 1), roll=0):
    x, y, z = pos
    sx, sy, sz = scale
    rgb = ",".join(f"{c / 255:.4f}" for c in bytes.fromhex(color))
    parts.append(f'p{len(parts)} = {shape} | scale({sx},{sz},{sy}) | rot(0,{-roll},0)'
                 f' | move({x},{-z},{y}) | mat("m{color}", color=({rgb}))')


def round_part(color, pos, radii, roll=0):
    part("icosphere(1,subdiv=1)", color, pos, radii, roll)


# A sunbird with an articulated wing pair, tail, beak and a cream bib.
ink, blue, gold, cream = "142843", "15818f", "ffac39", "ffe8b2"
round_part(blue, (0, 0, 0), (.115, .125, .195))
round_part(cream, (0, -.02, .075), (.105, .108, .14))
round_part(ink, (0, .096, .115), (.123, .114, .12))
round_part(gold, (0, .072, .235), (.044, .035, .062))
for sign in [-1, 1]:
    round_part(cream, (.083*sign, .105, .187), (.028, .035, .025))
    round_part(ink, (.092*sign, .109, .199), (.017, .023, .018))
    round_part(gold, (.049*sign, -.13, .03), (.021, .021, .046))
    for i in range(4):
        round_part(["1a506e", "158a9a", "52c3be", gold][i],
                   (sign*(.214 + i*.019), .025-i*.007, .056-i*.043),
                   (.19-i*.012, .032, .052), sign*(14-i*3))
    round_part(blue, (sign*.035, .008, -.205), (.041, .027, .134))
    round_part(gold, (sign*.035, .008, -.315), (.024, .018, .036))

wing_tracks = []
for side, sign in [("Left", 1), ("Right", -1)]:
    for suffix, amplitude, lag in [("Wing", 34, 0), ("WingTip", 18, .65)]:
        keys = [[k/20, 0, 0, round(sign*amplitude*math.sin(math.tau*k/8-lag), 5)]
                for k in range(9)]
        wing_tracks.append(rotation(side+suffix, *keys))
wing_tracks.append(rotation("TailBase", [0, -8, 0, 0], [.2, 9, 0, 0], [.4, -8, 0, 0]))
bird = build("Sunbird", source={"pipe": "\n".join(parts)},
             rig={"template": "winged", "iterations": 3,
                  "overrides": {"LeftWing": [.64, .51, .61], "RightWing": [.36, .51, .61],
                                "LeftWingTip": [.84, .60, .55], "RightWingTip": [.16, .60, .55]}},
             motions=[dict(name="flutter", duration=.4, loop=True, tracks=wing_tracks),
                      dict(name="perch", duration=1.6, loop=True, tracks=[
                          rotation("Head", [0, 0, 0, 0], [.45, 16, 0, -9],
                                   [.8, 0, 0, 0], [1.32, 0, 15, 0], [1.6, 0, 0, 0]),
                          rotation("TailBase", [0, 0, 0, 0], [.8, 9, 0, 0], [1.6, 0, 0, 0])])])

# Author once and transfer the gesture to a character with different proportions.
gesture = build("Gesture", source={"recipe": {"detail": "low", "clips": []}},
                motions=[dict(name="nod", duration=1.4, tracks=[
                    rotation("Neck", [0, 0, 0, 0], [.45, 0, 22, 0], [1.4, 0, 0, 0]),
                    rotation("Head", [0, 0, 0, 0], [.36, -5, 6, -8], [.7, 21, 8, -4],
                             [.96, 4, 10, 2], [1.4, 0, 0, 0])],
                    events=[dict(at=.7, name="nod")])])
traveler = build("Traveler", source={"recipe": {
    "name": "June", "expressive": True, "height": 1.61, "head_scale": 1.11,
    "coat": "#214363", "accent": "#ff813c", "hair_color": "#572638",
    "skin": "#dc875e", "iris": "#279c92", "clips": ["idle", "wave"]}},
    retarget=[dict(source=gesture, clip="nod", name="greet")])

# Static set, built by the same tool. Several layers of mountain ridges frame the trees.
parts.clear()
rng = random.Random(23)
snow, pine, spruce, timber = "acc7dc", "19505a", "34818a", "773e34"
part("cyl(1,0.22,segs=48)", snow, (0, -.11, -1), (11, 1, 11))
for i in range(12):
    x = i*2.4-13
    h = rng.uniform(2.8, 6)
    part("cone(2.55,0,1,segs=7)", "66849c", (x, h/2-.04, -9), (1, h, 1))
    part("cone(1.27,0,1,segs=7)", "a3b5c5", (x, .75*h, -9), (1, h/2, 1))
for i in range(23):
    x = rng.uniform(-7, 7)
    z = rng.uniform(-6, -1.8)
    h = rng.uniform(1.6, 4.1)
    part("cyl(0.085,1,segs=7)", timber, (x, .28*h, z), (1, .6*h, 1))
    for j in range(3):
        r = h*(.205-j*.034)
        part("cone(1,0,1,segs=8)", [pine, spruce, "469898"][j],
             (x, h*(.39+.19*j), z), (r, .48*h, r))
        part("cone(1,0,1,segs=8)", snow, (x, h*(.44+.19*j), z),
             (r*.82, .395*h, r*.82))
for i in range(34):
    x = rng.uniform(-3.7, 3.7)
    z = rng.uniform(-1.9, .8)
    if abs(x)<1.23 and z>-.56:
        continue
    r = rng.uniform(.12, .43)
    round_part("7599ae", (x, .05, z), (r, r*.56, r*.79))
    round_part(snow, (x, .13, z), (r*.91, r*.43, r*.75))
for i in range(7):
    part("box(1,1,1)", ["98553b","aa6442"][i%2], (0,-.033,i*.232-.7),
         (2.82, .078, .224))
for x in [-1.23, 1.23]:
    part("cyl(0.087,0.38,segs=12)", timber, (x, .188, -.64))
    part("cyl(0.1,0.04,segs=12)", gold, (x,.33,-.64))
    round_part(snow, (x,.385,-.64), (.105,.045,.105))
for y,radius,color,height in [(.55,.082,timber,1.1),(.13,.115,ink,.22),(.91,.1,gold,.048),
                              (1.07,.16,ink,.1),(1.14,.167,timber,.055),(1.18,.18,snow,.04)]:
    part(f"cyl({radius},{height},segs=12)",color,(.68,y,0))
stage = build("Overlook", source={"pipe":"\n".join(parts)})
build("WindPost","cutscene",duration=6, fps=30,actors=[
    dict(id="Overlook",source=stage),
    dict(id="Traveler",source=traveler,path=[point(0,-.46,.006,0,22),point(2,-.46,.006,0,35)],
         cues=[dict(at=0,clip="idle"),dict(at=1.25,clip="wave",blend=.24,loop=False),
               dict(at=3.19,clip="greet",blend=.2),dict(at=4.5,clip="idle",blend=.23)]),
    dict(id="Sunbird",source=bird,path=[point(0,2.05,1.86,-.9,-65,7),point(.8,1.61,1.85,-.1,-63,-8),
        point(1.52,.98,1.64,.13,-56),point(2.04,.72,1.55,0,-55),
        point(2.42,.68,1.345,0,-55),point(4.85,.68,1.345,0,-55),
        point(5.28,.48,1.89,.42,-35,-12),point(6,-.45,2.65,2.38,-15,-15)],
        cues=[dict(at=0,clip="flutter"),dict(at=2.36,clip="perch",blend=.16),
              dict(at=4.72,clip="flutter",blend=.15)])],
    camera=dict(fov=36,keys=[
        dict(at=0,position=[1.32,1.52,3.93],target=[.26,1.0,0]),
        dict(at=2.7,position=[.33,1.42,3.33],target=[.04,.98,0]),
        dict(at=2.75,cut=True,position=[1.15,1.54,1.81],target=[.10,1.29,0]),
        dict(at=4.8,position=[.73,1.48,1.63],target=[.07,1.30,0]),
        dict(at=6,position=[-.12,1.62,3.61],target=[-.04,1.43,.55])]),
    events=[dict(at=2.42,name="land"),dict(at=4.85,name="depart")])
