#!/usr/bin/env python3
"""Compact code map from a graphify graph.json (AST only, no model calls).

usage: build_codemap.py GRAPH_JSON OUT_MD [COMMIT]
"""
import collections, json, sys

ZONES = [
    "crates/horizon-client/src/lan/",
    "crates/horizon-server/src/",
    "crates/horizon-mods/src/",
    "mods-local/leafsmp/src/",
    "crates/horizon-protocol/src/packets/play",
]


def crate(path):
    p = path.split("/")
    if p[0] == "crates":
        return p[1]
    if p[0] == "mods-local":
        return "mods-local/" + p[1]
    return p[0]


def main():
    graph = json.load(open(sys.argv[1]))
    out, commit = sys.argv[2], sys.argv[3] if len(sys.argv) > 3 else "?"
    nodes = {n["id"]: n for n in graph["nodes"]}
    links = graph["links"]
    indeg, files = collections.Counter(), collections.defaultdict(list)
    cross = collections.defaultdict(collections.Counter)
    for e in links:
        s, t = nodes.get(e["source"]), nodes.get(e["target"])
        if not s or not t:
            continue
        sf, tf = s.get("source_file", ""), t.get("source_file", "")
        if e["relation"] in ("calls", "references", "implements") and sf != tf:
            indeg[t["id"]] += 1
        if sf and tf and crate(sf) != crate(tf) and e["relation"] in ("calls", "references", "imports_from"):
            cross[crate(sf)][crate(tf)] += 1
    for n in nodes.values():
        if n.get("source_file"):
            files[n["source_file"]].append(n)

    lines = [
        "# Code map (generated, do not edit)",
        "",
        f"Source: graphify AST graph of `crates/`, `mods-local/`, `xtask/` at {commit}: "
        f"{len(nodes)} symbols, {len(links)} links. Refresh: `tools/leaf/refresh_graph.sh`.",
        "Ask the full graph instead of reading files: `graphify explain \"Hub\" --graph $LEAF_GRAPH`, "
        "`graphify path \"Hub\" \"Chunk\" --graph $LEAF_GRAPH` (see LEAF.md).",
        "",
        "## Crates (files, symbols, who they call into most)",
        "",
        "| crate | files | symbols | calls/uses into |",
        "|---|---|---|---|",
    ]
    per = collections.defaultdict(lambda: [0, 0])
    for f, ns in files.items():
        per[crate(f)][0] += 1
        per[crate(f)][1] += len(ns)
    for c, (nf, nn) in sorted(per.items(), key=lambda kv: -kv[1][1]):
        deps = ", ".join(f"{d} {k}" for d, k in cross[c].most_common(4))
        lines.append(f"| {c} | {nf} | {nn} | {deps} |")

    lines += ["", "## Most-used symbols overall (the core abstractions)", ""]
    for nid, k in indeg.most_common(25):
        n = nodes[nid]
        lines.append(f"- `{n['label']}` {n.get('source_file','')}:{n.get('source_location','')} ({k} users)")

    lines += ["", "## Server hot zones (file: most-used symbols)", ""]
    for z in ZONES:
        lines.append(f"### {z}")
        for f in sorted(x for x in files if x.startswith(z)):
            ns = files[f]
            top = sorted(ns, key=lambda n: -indeg[n["id"]])
            top = [n for n in top if indeg[n["id"]] > 0][:6]
            names = ", ".join(f"{n['label']}@{n.get('source_location','')}" for n in top) or "-"
            lines.append(f"- `{f.split('/src/')[-1]}` ({len(ns)} symbols): {names}")
        lines.append("")
    open(out, "w").write("\n".join(lines) + "\n")
    print(f"{out}: {len(lines)} lines")


main()
