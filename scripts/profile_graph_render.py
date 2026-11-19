#!/usr/bin/env python3
"""Compare saved release test executables without compiling during measurements.

Build each with cargo test --release --features desktop,mcp --lib --no-run;
the ignored profile_graph_render test emits the machine-readable measurement.
This measures headless egui CPU work, not a native application frame rate.
"""
import argparse
import datetime
import hashlib
import json
from pathlib import Path
import statistics
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--pairs", type=int, default=6)
    args = parser.parse_args()
    if not 2 <= args.pairs <= 20:
        parser.error("Use between 2 and 20 alternating pairs")
    root = Path(__file__).resolve().parents[1]
    output = args.output.absolute()
    if not output.resolve().is_relative_to((root / "artifacts").resolve()):
        parser.error("Keep output inside the project's artifacts directory")
    output.mkdir(parents=True, exist_ok=False)
    binaries = {"baseline": args.baseline.resolve(strict=True),
                "candidate": args.candidate.resolve(strict=True)}
    hashes = {label: hashlib.sha256(path.read_bytes()).hexdigest() for label, path in binaries.items()}
    if hashes["baseline"] == hashes["candidate"]:
        raise SystemExit("Baseline and candidate executables are identical; rebuild with distinct package identities")
    runs = []
    reference = None
    for pair in range(args.pairs):
        order = ["baseline", "candidate"] if pair % 2 == 0 else ["candidate", "baseline"]
        for label in order:
            print(f"Pair {pair + 1}/{args.pairs}: {label}", flush=True)
            result = subprocess.run(
                [str(binaries[label]), "profile_graph_render", "--ignored", "--nocapture"],
                cwd=root, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            stem = output / f"pair-{pair + 1:02}-{label}"
            stem.with_suffix(".txt").write_text(result.stdout)
            if result.returncode:
                raise SystemExit(f"{label} exited {result.returncode}; see {stem}.txt")
            lines = [line.removeprefix("GRAPH_RENDER_PROFILE ")
                     for line in result.stdout.splitlines()
                     if line.startswith("GRAPH_RENDER_PROFILE ")]
            if len(lines) != 1:
                raise SystemExit("Expected exactly one profile result")
            data = json.loads(lines[0])
            if not data["optimized"] or data["profile"] != "fixed-layout-egui-cpu-v4":
                raise SystemExit("Both binaries must use the corrected release profile")
            expected_package = "note-lab-graph-baseline" if label == "baseline" else "note-lab"
            if data["package"] != expected_package:
                raise SystemExit(f"Wrong compiled package for {label}: {data['package']}")
            for row in data["rows"]:
                expected_hits = 60 if label == "candidate" and row["mode"] not in ["pan", "arranging"] else 0
                if row["cached_frames"] != expected_hits:
                    raise SystemExit(f"Unexpected cache usage for {label}: {row}")
            signature = [(row["notes"], row["mode"], row["edges"], row["vertices"],
                          row["indices"], row["geometry_sha256"]) for row in data["rows"]]
            if reference is None:
                reference = signature
            if signature != reference:
                raise SystemExit(f"Drawing geometry changed in {stem}; inspect before accepting")
            stem.with_suffix(".json").write_text(json.dumps(data, indent=2) + "\n")
            runs.append({"pair": pair + 1, "label": label, "data": data})
    rows = []
    for index, signature in enumerate(reference):
        row = {"notes": signature[0], "mode": signature[1], "edges": signature[2],
               "vertices": signature[3], "indices": signature[4],
               "geometry_sha256": signature[5]}
        for metric in ["ui_median_us", "mesh_median_us", "total_median_us"]:
            values = {label: [run["data"]["rows"][index][metric] for run in runs
                              if run["label"] == label] for label in binaries}
            before, after = [statistics.median(values[label]) for label in binaries]
            ratios = [1 - values["candidate"][i] / values["baseline"][i]
                      for i in range(args.pairs)]
            row[metric] = {"baseline": before, "candidate": after,
                           "paired_reduction_percent_median": 100 * statistics.median(ratios),
                           "paired_reduction_percent_range": [100 * min(ratios), 100 * max(ratios)],
                           "runs": values}
        rows.append(row)
    summary = {
        "created_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "pairs": args.pairs, "alternating_order": True, "geometry_equal_all_runs": True,
        "binary_sha256": hashes,
        "hardware_model": subprocess.check_output(["sysctl", "-n", "hw.model"], text=True).strip(),
        "macos": subprocess.check_output(["sw_vers", "-productVersion"], text=True).strip(),
        "profile": "fixed-layout-egui-cpu-v4", "rows": rows,
        "limits": "Synthetic fixed layouts; no GPU, native events, simulation, indexing or retrieval. "
                  "CPU timings are not FPS or a comparison with another application. "
                  "Paired range is descriptive, not a confidence interval."
    }
    (output / "comparison.json").write_text(json.dumps(summary, indent=2) + "\n")
    print("All geometry matches. Comparison:", output / "comparison.json", flush=True)


if __name__ == "__main__":
    main()
