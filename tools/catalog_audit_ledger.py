"""Condense the two native test outputs to one searchable TSV. See docs/catalog-audit.md."""
import argparse
import csv
import json
import sys
from pathlib import Path


def summarize(surface_log, other_json):
    rows = {}
    def add(id_, kind, cases, fixture, result):
        if id_ in rows:
            raise ValueError(f"Duplicate family: {id_}")
        rows[id_] = (kind, cases, fixture, result)

    for line in surface_log.read_text().splitlines():
        if not line.startswith("{"):
            continue
        r = json.loads(line)
        if "nearestHostDistance" not in r:
            continue
        low, high = r["nearestHostDistance"], r["farthestHostDistance"]
        label = "inside only" if high <= 0 else "outside only" if low >= 0 else "both signs"
        add(r["id"], "surface", r["cases"], r["host"], label)
    for r in json.loads(other_json.read_text()):
        fixtures = r["defaultFixtures"]
        if r["kind"] == "tip":
            probe = lambda f: ("overlap" if f["overlapProbes"] else "no sampled overlap") + (
                "+exposure" if f["exposedProbes"] else "+no sampled exposure")
            add(r["id"], "tip", len(r["evaluated"]), ",".join(f["socket"] for f in fixtures),
                "; ".join(f["socket"] + ": " + probe(f) for f in fixtures))
        else:
            add(r["id"], r["kind"], len(r["evaluated"]), "unsupported native slot", fixtures[0]["reason"])
    lock = json.loads((Path(__file__).resolve().parents[1] / "library" / "LOCK.json").read_text())
    expected = {k[len("parts/"):-5] for k in lock if k.startswith("parts/") and k.endswith(".json")}
    if set(rows) != expected:
        raise ValueError(f"Missing/extra ledger IDs: {sorted(set(rows) ^ expected)}")
    writer = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
    writer.writerow(("family", "kind", "native_evaluation_cases", "default_fixture", "neutral_probe_or_limit"))
    for id_ in sorted(rows):
        writer.writerow((id_, *rows[id_]))


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("surface_log", type=Path)
    cli.add_argument("other_json", type=Path)
    args = cli.parse_args()
    summarize(args.surface_log, args.other_json)
