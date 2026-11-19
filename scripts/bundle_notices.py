"""Copy available dependency license/notice texts with their package provenance."""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess


def collect(root: Path, destination: Path):
    supplement_root = root / "third_party/source-notices"
    supplements = json.loads((supplement_root / "manifest.json").read_text())
    result = subprocess.run(
        ["sh", "scripts/cargo.sh", "metadata", "--locked", "--offline", "--format-version", "1",
         "--features", "desktop,mcp", "--filter-platform", "aarch64-apple-darwin"],
        cwd=root, text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True)
    metadata = json.loads(result.stdout)
    packages = {p["id"]: p for p in metadata["packages"]}
    nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
    todo = [metadata["resolve"]["root"]]
    reached = set()
    while todo:
        package = todo.pop()
        if package in reached:
            continue
        reached.add(package)
        todo.extend(d["pkg"] for d in nodes[package]["deps"])
    rows = []
    destination.mkdir(parents=True, exist_ok=False)
    for package_id in sorted(reached):
        package = packages[package_id]
        if not package["source"]:
            continue
        source = Path(package["manifest_path"]).parent
        candidates = {p for p in source.rglob("*") if p.is_file() and not p.is_symlink()
                      and len(p.relative_to(source).parts) <= 4
                      and any(word in p.name.upper() for word in ["LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT", "UNLICENSE"])}
        if package.get("license_file"):
            license_file = (source / package["license_file"]).resolve(strict=True)
            if not license_file.is_relative_to(source.resolve()):
                raise ValueError(f"License file escapes package: {package['name']}")
            candidates.add(license_file)
        texts = []
        for path in sorted(candidates):
            relative = path.relative_to(source)
            target = destination / f"{package['name']}-{package['version']}" / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(path, target)
            texts.append({"file": target.relative_to(destination).as_posix(),
                          "sha256": hashlib.sha256(target.read_bytes()).hexdigest()})
        package_key = f"{package['name']}-{package['version']}"
        for entry in supplements:
            if package_key not in entry["packages"]:
                continue
            path = (supplement_root / entry["file"]).resolve(strict=True)
            if not path.is_relative_to(supplement_root.resolve()):
                raise ValueError(f"Supplement escapes notice directory: {package_key}")
            raw = path.read_bytes()
            if hashlib.sha256(raw).hexdigest() != entry["sha256"]:
                raise ValueError(f"Supplement hash mismatch: {entry['file']}")
            target = destination / package_key / "upstream" / entry["name"]
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(raw)
            texts.append({"file": target.relative_to(destination).as_posix(),
                          "sha256": entry["sha256"], "source_url": entry["url"],
                          "source_commit": entry["commit"], "git_blob_sha": entry["sha"],
                          "provenance_note": entry.get("provenance_note")})
        rows.append({"name": package["name"], "version": package["version"],
                     "declared_license": package["license"], "repository": package.get("repository"),
                     "authors": package.get("authors", []),
                     "texts": texts})
    inventory = {"target": "aarch64-apple-darwin", "features": ["desktop", "mcp"],
                 "scope": "Reachable Cargo dependencies, including build dependencies. Available crate and hash-verified upstream notices are retained. Some upstream notices describe licensing without containing the full terms. This inventory is not a distribution license audit.",
                 "no_text_available": [f"{p['name']}-{p['version']}" for p in rows if not p["texts"]],
                 "packages": rows}
    (destination / "inventory.json").write_text(json.dumps(inventory, indent=2) + "\n")
    return inventory
