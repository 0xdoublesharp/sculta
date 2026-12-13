"""Compare warm native MCP queries, including auto-lint and stdio, against a second build."""

import argparse
import json
import re
import statistics
import subprocess
import time
from contextlib import ExitStack
from pathlib import Path

HERE = Path(__file__).resolve().parent


def cases():
    for count in (16, 32, 64, 128):
        code = f"a=cyl(1,2,segs=64) | array({count},(3,0,0))"
        yield f"section-{count}", [code], "section(a,0)", f"loops={count} "
    plate = (HERE / "csg/plate100_batch.sculta").read_text()
    yield "plate-100", [plate], "section(p,0)", "loops=101 area=92.9767"
    pins = 'a=box(1,1,1)\ninst(a,at=[(i*3+3,0,0) for i in range(512)],name="item")'
    edits = ["a=box(1,1,2)", "a=box(1,1,1)"] * 32
    yield "history-0", [pins], "section(a,0)", "loops=1 area=1.0000"
    yield "history-64", [pins, *edits], "section(a,0)", "loops=1 area=1.0000"
    assembly = (
        "base=box(27,27,2,z0=-2)\n_p=sphere(1,segs=32)\n"
        'inst(_p,at=[(3*(i%8)-10.5,3*floor(i/8)-10.5,1) for i in range(64)],name="item")'
    )
    yield "contacts-64", [assembly], "section(base,-1)", "loops=1 area=729.0000"


def call(process, code):
    request = {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
               "params": {"name": "eval", "arguments": {"code": code, "strict": True}}}
    data = (json.dumps(request) + "\n").encode()
    start = time.perf_counter_ns()
    process.stdin.write(data)
    process.stdin.flush()
    raw = process.stdout.readline()
    elapsed = (time.perf_counter_ns() - start) / 1e6
    response = json.loads(raw)["result"]
    text = response["content"][0]["text"]
    if response["isError"] or "WT=ok NM=0 B=0" not in text:
        raise RuntimeError(text)
    return elapsed, re.sub(r"\[[\d.]+ms\]", "", text)


def compare(binaries, case, reps):
    name, setup, query, expected = case
    with ExitStack() as stack:
        servers = [stack.enter_context(subprocess.Popen(
            [binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE
        )) for binary in binaries]
        for code in setup:
            if call(servers[0], code)[1] != call(servers[1], code)[1]:
                raise RuntimeError(f"{name} setup results differ")
        samples = [[], []]
        reference = None
        for run in range(reps + 4):
            for i in (0, 1) if run % 2 else (1, 0):
                ms, text = call(servers[i], query)
                if expected not in text or (reference is not None and text != reference):
                    raise RuntimeError(f"{name} unexpected query result\n{text}\nprior\n{reference}")
                reference = text
                if run >= 4:
                    samples[i].append(ms)
        before, after = map(statistics.median, samples)
        print(f"{name:14} {before:10.4f} {after:10.4f} {before / after:8.2f}x", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True, type=Path)
    parser.add_argument("--bin", default=HERE.parent / "target/release/sculta-mcp", type=Path)
    parser.add_argument("--reps", default=21, type=int)
    args = parser.parse_args()
    if args.reps < 1:
        parser.error("--reps must be positive")
    print(f"Median round trip in ms, {args.reps} samples per build, four warmups")
    print("workload         baseline    current   speedup")
    for case in cases():
        compare([args.baseline.resolve(), args.bin.resolve()], case, args.reps)


if __name__ == "__main__":
    main()
