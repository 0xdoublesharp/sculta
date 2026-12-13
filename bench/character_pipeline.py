"""Compare release character MCP servers. Require the same GLB and standard PNG bytes."""

import argparse
import json
from pathlib import Path
from statistics import median
import subprocess
import tempfile
from time import perf_counter_ns
from contextlib import contextmanager

ROOT = Path(__file__).resolve().parent.parent
EXAMPLES = ROOT / "crates/sculta-character/examples"


@contextmanager
def server(binary, root):
    with subprocess.Popen([binary, "--mcp", "--root", root], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE) as process:
        def call(tool, args):
            msg = {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                   "params": {"name": "character_" + tool, "arguments": args}}
            process.stdin.write((json.dumps(msg) + "\n").encode())
            process.stdin.flush()
            result = json.loads(process.stdout.readline())["result"]
            if result.get("isError"):
                raise RuntimeError(result["content"][0]["text"])
            return json.loads(result["content"][0]["text"])

        try:
            yield call
        finally:
            process.stdin.close()


def compare(label, before, after, paths, count, round_index):
    samples = [[], []]
    for k in range(-1, count):
        files = [None, None]
        for i in ((0, 1) if (k + round_index) % 2 else (1, 0)):
            start = perf_counter_ns()
            result = (before, after)[i](k)
            elapsed = (perf_counter_ns() - start) / 1e6
            if k >= 0:
                samples[i].append(elapsed)
            outputs = paths(i)
            files[i] = [p.read_bytes() for p in outputs]
            if label == "batch-8" and i == 1:
                workers = result["workers"]
        if files[0] != files[1]:
            raise RuntimeError(f"{label} sample {k} changed output bytes")
    a, b = map(median, samples)
    extra = f" ({workers} workers)" if label == "batch-8" else ""
    print(f"{label:24} {a:8.3f} -> {b:8.3f} ms  {a/b:6.2f}x{extra}", flush=True)


def benchmark(root, old, new, round_index):
    print(f"Round {round_index + 1}, medians including MCP and writes")
    recipes = [json.loads((EXAMPLES / (n + ".json")).read_text()) for n in ("piper", "rowan")]
    for recipe in recipes:
        name = recipe["name"]
        paths = [{"glb": str(root / f"{i}.glb"), "preview": str(root / f"{i}.png"),
                  "viewer": str(root / f"{i}.html"), "atlas": str(root / f"{i}-atlas.png")}
                 for i in range(2)]
        compare(name + " full quality",
                lambda k: old("build", dict(recipe=recipe, pose="wave", phase=.55, **paths[0])),
                lambda k: new("build", dict(recipe=recipe, pose="wave", phase=.55, **paths[1])),
                lambda i: list(map(Path, paths[i].values())), 7, round_index)
        new("edit", {"action": "create", "recipe": recipe, "glb": paths[1]["glb"]})

        def clips(k):
            return [c for j, c in enumerate(["idle", "walk", "run", "wave"]) if (k+1) & (1 << j)]

        compare(name + " change clips",
                lambda k: old("build", {"recipe": dict(recipe, clips=clips(k)), "glb": paths[0]["glb"]}),
                lambda k: new("edit", {"recipe": {"clips": clips(k)}, "glb": paths[1]["glb"]}),
                lambda i: [Path(paths[i]["glb"])], 15, round_index)
        compare(name + " recolor GLB",
                lambda k: old("build", {"recipe": dict(recipe, coat=f"#aa{k+1:04x}"), "glb": paths[0]["glb"]}),
                lambda k: new("edit", {"recipe": {"coat": f"#aa{k+1:04x}"}, "glb": paths[1]["glb"]}),
                lambda i: [Path(paths[i]["glb"])], 7, round_index)
        new("edit", {"recipe": recipe})

        def preview(i, k):
            return {"pose": "run", "phase": (k+1)/8, "size": 256, "preview": paths[i]["preview"]}

        compare(name + " full PNG 256",
                lambda k: old("build", dict(recipe=recipe, **preview(0, k))),
                lambda k: new("edit", preview(1, k)),
                lambda i: [Path(paths[i]["preview"])], 7, round_index)
        # The draft intentionally changes shading. Compare both new draft paths.
        compare(name + " draft 256 new",
                lambda k: new("build", dict(recipe=recipe, draft=True, **preview(0, k))),
                lambda k: new("edit", dict(draft=True, **preview(1, k))),
                lambda i: [Path(paths[i]["preview"])], 7, round_index)

    def jobs(i, k):
        return [{"recipe": dict(recipes[j//4], name=f"Scout{j}", coat=f"#{k+1:02x}bb{j:02x}"),
                 "glb": str(root / f"{i}-{j}.glb")} for j in range(8)]

    compare("batch-8", lambda k: [old("build", job) for job in jobs(0, k)],
            lambda k: new("batch", {"jobs": jobs(1, k)}),
            lambda i: [Path(job["glb"]) for job in jobs(i, 0)], 5, round_index)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--bin", type=Path, default=ROOT / "target/release/sculta-character")
    parser.add_argument("--scratch", type=Path, required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=args.scratch) as folder:
        root = Path(folder).resolve()
        with server(args.baseline.resolve(), root) as old, server(args.bin.resolve(), root) as new:
            for r in range(2):
                benchmark(root, old, new, r)


if __name__ == "__main__":
    main()
