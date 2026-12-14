"""Compare end-to-end static exports of the same 16 by 16 field of lamps."""

import json
from pathlib import Path
from statistics import median
from struct import unpack_from
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import perf_counter

sys.path.insert(
    0, str(Path(__file__).resolve().parents[1] / "crates/sculta-character/examples")
)
from prop_kit import lantern  # noqa: E402


def scene_metrics(path):
    data = path.read_bytes()
    doc = json.loads(data[20 : 20 + unpack_from("<I", data, 12)[0]])
    materials = {}
    lo, hi = [float("inf")] * 3, [float("-inf")] * 3

    def walk(n, origin):
        node = doc["nodes"][n]
        assert node.get("rotation", [0, 0, 0, 1]) == [0, 0, 0, 1]
        position = [x + y for x, y in zip(origin, node.get("translation", [0] * 3))]
        if "mesh" in node:
            for p in doc["meshes"][node["mesh"]]["primitives"]:
                mat = json.dumps(doc["materials"][p["material"]], sort_keys=True)
                materials[mat] = (
                    materials.get(mat, 0) + doc["accessors"][p["indices"]]["count"] // 3
                )
                xyz = doc["accessors"][p["attributes"]["POSITION"]]
                for i in range(3):
                    lo[i] = min(lo[i], xyz["min"][i] + position[i])
                    hi[i] = max(hi[i], xyz["max"][i] + position[i])
        for child in node.get("children", []):
            walk(child, position)

    for n in doc["scenes"][0]["nodes"]:
        walk(n, [0] * 3)
    return materials, [round(c, 4) for c in lo + hi]


def compare(tool, root):
    lamp = lantern()
    lamp.pop("lod_ratio")
    # The existing character asset path evaluates inst() once per component,
    # then merges the placed geometry into its static GLB.
    grid = "[(4*(i%16),4*floor(i/16),0) for i in range(256)]"
    code = "\n".join(
        f'inst({line.split(" = ", 1)[1]},at={grid},name="row{i}")'
        for i, line in enumerate(lamp["parts"][0]["pipe"].splitlines())
    )
    lamp["placements"] = [
        dict(name=f"post{i}", position=[4 * (i % 16), 0, -4 * (i // 16)])
        for i in range(256)
    ]
    samples = {name: [] for name in ("merged", "shared", "cached")}

    def timed(kind, path):
        cmd = "asset" if kind == "merged" else "props"
        request = (
            dict(source={"pipe": code}, glb=str(path))
            if cmd == "asset"
            else dict(jobs=[dict(lamp, glb=str(path))])
        )
        payload = json.dumps(request).encode()
        start = perf_counter()
        proc = subprocess.run(
            [tool, cmd, "--root", root], input=payload, capture_output=True
        )
        elapsed = (perf_counter() - start) * 1000
        if proc.returncode:
            raise SystemExit(proc.stdout.decode() + proc.stderr.decode())
        if cmd == "props":
            assert json.loads(proc.stdout)["jobs"][0]["cached"] == (kind == "cached")
        return elapsed

    for i in range(8):
        merged, shared = root / f"merged{i}.glb", root / f"shared{i}.glb"
        order = [("merged", merged), ("shared", shared)]
        for kind, path in order[:: (-1 if i % 2 else 1)] + [("cached", shared)]:
            ms = timed(kind, path)
            if i:  # warm up the executable once
                samples[kind].append(ms)
        before, after = scene_metrics(merged), scene_metrics(shared)
        assert before == after, (before, after)
    size = shared.stat().st_size + shared.with_suffix(".prop.json").stat().st_size
    print(
        json.dumps(
            dict(
                triangles=sum(before[0].values()),
                bounds=before[1],
                trials=len(samples["shared"]),
                median_ms={key: round(median(v), 3) for key, v in samples.items()},
                merged_bytes=merged.stat().st_size,
                shared_with_manifest_bytes=size,
            )
        )
    )


if __name__ == "__main__":
    with TemporaryDirectory(dir=Path(sys.argv[2]).resolve()) as tmp:
        compare(Path(sys.argv[1]).resolve(), Path(tmp))
