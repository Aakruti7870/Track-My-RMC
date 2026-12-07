#!/usr/bin/env python3
"""Private-runner Semgrep CE gate. Never send repository source to a scanner service."""
import argparse
import collections
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
from ruamel.yaml import YAML

RULES_REV = "a5ad1714f00c9f7fde980cab0ea1d6dc6d414fd2"
GROUPS = {
    "rust": ("rust",),
    "javascript-typescript": ("javascript", "typescript"),
    "actions": ("yaml/github-actions/security",),
}
EXTENSIONS = {
    "rust": {".rs"},
    "javascript-typescript": {".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts"},
    "actions": {".yaml", ".yml"},
}
# These patterns catch explicit disabling of authentication/TLS validation.
MANDATORY = {"reqwest-accept-invalid", "detect-eval-with-expression",
             "run-shell-injection", "github-script-injection",
             "github-actions-mutable-action-tag", "pull-request-target-code-checkout",
             "workflow-run-target-code-checkout"}
LOCAL_RUST = [
    {"id": "trackmyrmc-rust-disable-tls", "languages": ["rust"], "severity": "ERROR",
     "message": "Do not disable TLS certificate or hostname validation.",
     "pattern-either": [{"pattern": "$B.danger_accept_invalid_certs(true)"},
                        {"pattern": "$B.danger_accept_invalid_hostnames(true)"}]},
    {"id": "trackmyrmc-rust-disable-jwt-signature", "languages": ["rust"], "severity": "ERROR",
     "message": "JWT signature validation must not be disabled.",
     "pattern": "$V.insecure_disable_signature_validation()"},
    {"id": "trackmyrmc-rust-dynamic-sqlx", "languages": ["rust"], "severity": "WARNING",
     "message": "Review dynamically constructed SQL; bind data and allowlist SQL identifiers.",
     "metadata": {"impact": "HIGH", "confidence": "LOW", "category": "security"},
     "pattern-either": [{"pattern": "sqlx::query(&format!(...))"},
                        {"pattern": "sqlx::query_as(&format!(...))"},
                        {"pattern": "sqlx::query_scalar(&format!(...))"}]},
]
CANARIES = {
    "rust": ("probe.rs", "fn probe() { reqwest::Client::builder().danger_accept_invalid_certs(true); }\n",
             "fn safe() { reqwest::Client::builder().danger_accept_invalid_certs(false); }\n",
             "trackmyrmc-rust-disable-tls"),
    "javascript-typescript": ("probe.ts", "const x = location.search; eval(location.search);\n",
                              "const x = location.search; console.log(x);\n",
                              "detect-eval-with-expression"),
    "actions": (".github/workflows/probe.yml",
                "name: probe\non: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n",
                "name: probe\non: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262\n",
                "github-actions-mutable-action-tag"),
}

def text_upper(value):
    return str(value or "").upper()

def blocking(rule):
    md = rule.get("metadata") or {}
    return (text_upper(rule.get("severity")) in {"ERROR", "HIGH", "CRITICAL"}
            or rule["id"].rsplit(".", 1)[-1] in MANDATORY
            or (text_upper(md.get("impact")) in {"HIGH", "CRITICAL"}
                and text_upper(md.get("confidence")) in {"HIGH", "MEDIUM"}))

def load_rules(group, upstream):
    rules = []
    for folder in GROUPS[group]:
        root = upstream / folder
        if not root.is_dir():
            raise RuntimeError("Pinned rule pack directory missing")
        for file in sorted(root.rglob("*")):
            if file.suffix not in {".yml", ".yaml"} or ".test." in file.name:
                continue
            if group != "actions" and "security" not in file.relative_to(root).parts:
                continue
            data = YAML(typ="safe").load(file.read_text(encoding="utf-8"))
            if not isinstance(data, dict) or not isinstance(data.get("rules"), list):
                continue
            for rule in data["rules"]:
                if not isinstance(rule, dict) or not rule.get("id"):
                    raise RuntimeError("Invalid rule in pinned pack")
                rule = dict(rule)
                prefix = ".".join(file.relative_to(upstream).with_suffix("").parts)
                rule["id"] = prefix + "." + rule["id"]
                rules.append(rule)
    if not rules:
        raise RuntimeError("No upstream rules loaded")
    if group == "rust":
        rules.extend(LOCAL_RUST)
    ids = [rule["id"] for rule in rules]
    if len(ids) != len(set(ids)):
        raise RuntimeError("Duplicate Semgrep rule IDs")
    return rules

def targets(group, repo):
    raw = subprocess.check_output(["git", "ls-files", "-z"], cwd=repo)
    files = []
    for value in raw.decode("utf-8").split("\0"):
        if not value:
            continue
        path = Path(value)
        if path.suffix not in EXTENSIONS[group]:
            continue
        if group == "actions" and not value.startswith((".github/workflows/", ".github/actions/")):
            continue
        # Third-party vendored source is governed by the dependency audit, not the first-party gate.
        if value.startswith("backend/vendor/"):
            continue
        if not (repo / path).is_file() or (repo / path).is_symlink():
            raise RuntimeError("Tracked scan target missing or a symlink")
        files.append(value)
    if not files:
        raise RuntimeError("No tracked files in scan group")
    return sorted(files)

def scan(config, root, files, output):
    raw = output.with_suffix(".raw.json")
    log = output.with_suffix(".private.log")
    args = ["semgrep", "scan", "--config", str(config), "--metrics=off",
            "--disable-version-check", "--strict", "--disable-nosem",
            "--no-git-ignore", "--no-rewrite-rule-ids", "--max-target-bytes", "0",
            "--timeout", "60",
            "--json", "--output", str(raw), "--", *files]
    try:
        with log.open("w", encoding="utf-8") as stream:
            result = subprocess.run(args, cwd=root, stdout=stream, stderr=stream, check=False)
        if result.returncode:
            print("Semgrep scanner failed with exit", result.returncode, "(raw diagnostics withheld)")
        if not raw.is_file():
            raise RuntimeError("Scanner did not produce JSON")
        data = json.loads(raw.read_text(encoding="utf-8"))
        if result.returncode or data.get("errors"):
            types = collections.Counter(str(err.get("type", "unknown"))[:100]
                                        for err in data.get("errors", []))
            print("Scanner error categories:", dict(types))
            raise RuntimeError("Incomplete static analysis")
        if not isinstance(data.get("results"), list) or not isinstance(data.get("paths", {}).get("scanned"), list):
            raise RuntimeError("Incomplete Semgrep JSON schema")
        scanned = {os.path.relpath(root / path, root) for path in data["paths"]["scanned"]}
        missing = set(files) - scanned
        if missing:
            print("Scan coverage incomplete:", len(missing), "missing targets of", len(files))
            raise RuntimeError("Some tracked targets were not scanned")
        return data["results"], len(scanned)
    finally:
        raw.unlink(missing_ok=True)
        log.unlink(missing_ok=True)

def verify_canary(group, config, rule_map, temp):
    name, bad, good, expected = CANARIES[group]
    probe = temp / "probe"
    probe.mkdir()
    source = probe / name
    source.parent.mkdir(parents=True, exist_ok=True)
    source.write_text(bad, encoding="utf-8")
    results, _ = scan(config, probe, [name], temp / "canary-bad.json")
    if not any(item["check_id"].rsplit(".", 1)[-1] == expected
               and blocking(rule_map[item["check_id"]]) for item in results):
        raise RuntimeError("Positive scanner and gate canary failed")
    source.write_text(good, encoding="utf-8")
    results, _ = scan(config, probe, [name], temp / "canary-good.json")
    if any(item["check_id"].rsplit(".", 1)[-1] == expected for item in results):
        raise RuntimeError("Negative scanner canary failed")
    print("Synthetic positive and negative scanner canaries passed")

def run(group, repo, upstream, report):
    rules = load_rules(group, upstream)
    rule_map = {rule["id"]: rule for rule in rules}
    files = targets(group, repo)
    with tempfile.TemporaryDirectory(prefix="tmrmc-semgrep-") as directory:
        temp = Path(directory)
        config = temp / "rules.json"
        config.write_text(json.dumps({"rules": rules}), encoding="utf-8")
        verify_canary(group, config, rule_map, temp)
        results, scanned = scan(config, repo, files, temp / "repository.json")
    sanitized = []
    for item in results:
        rule = rule_map.get(item["check_id"])
        if rule is None:
            raise RuntimeError("Unexpected rule ID from scanner")
        path = os.path.relpath(repo / item["path"], repo)
        if path not in files:
            raise RuntimeError("Finding outside expected source scope")
        md = rule.get("metadata") or {}
        sanitized.append({"rule": rule["id"], "path": path, "line": item["start"]["line"],
                          "severity": rule["severity"], "impact": md.get("impact"),
                          "confidence": md.get("confidence"), "blocking": blocking(rule)})
    count = sum(item["blocking"] for item in sanitized)
    data = {"group": group, "rules_revision": RULES_REV, "rules": len(rules),
            "tracked_targets": len(files), "scanned_targets": scanned,
            "blocking_findings": count, "review_findings": len(sanitized) - count,
            "findings": sanitized, "status": "BLOCKED" if count else "PASS"}
    report.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({key: value for key, value in data.items() if key != "findings"}))
    return 1 if count else 0

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--group", choices=GROUPS, required=True)
    parser.add_argument("--repo", type=Path, required=True)
    parser.add_argument("--rules", type=Path, required=True)
    parser.add_argument("--report", type=Path, required=True)
    args = parser.parse_args()
    report = args.report.resolve()
    try:
        revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=args.rules, text=True).strip()
        if revision != RULES_REV:
            raise RuntimeError("Unexpected upstream rule revision")
        return run(args.group, args.repo.resolve(), args.rules.resolve(), report)
    except Exception as error:
        # No raw source snippets or match data in logs/artifacts.
        report.write_text(json.dumps({"group": args.group, "status": "ERROR",
                                     "error_type": type(error).__name__}) + "\n", encoding="utf-8")
        print("Static analysis blocked:", type(error).__name__)
        if isinstance(error, RuntimeError):
            print(str(error))
        return 2

if __name__ == "__main__":
    raise SystemExit(main())
