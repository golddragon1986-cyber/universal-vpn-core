"""Store provider routing data separately from the connection index."""

import hashlib
import json
from pathlib import Path
import re

from durable_io import sync_dir, write


DIRECTORY = "profile-scenarios"
FILENAME = re.compile(r"[0-9a-f]{64}\.json")
TRANSPORT = ("policy", "proxies", "fallback_target", "pool_groups")
ROOT = Path("/etc/mihomo/rules")


def _bytes(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode("utf-8")


def _fingerprint(value):
    return hashlib.sha256(_bytes(value)).hexdigest()


def _store(directory, payload):
    raw = _bytes(payload)
    ref = hashlib.sha256(raw).hexdigest() + ".json"
    path = directory / ref
    if directory.is_symlink() or path.is_symlink():
        raise ValueError("Недопустимый файл сценария подписки.")
    if not path.is_file():
        directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        write(path, raw)
    return ref


def _load(ref):
    if not isinstance(ref, str) or not FILENAME.fullmatch(ref):
        raise ValueError("Недопустимый файл сценария подписки.")
    path = ROOT / DIRECTORY / ref
    if path.is_symlink() or path.parent.is_symlink():
        raise ValueError("Недопустимый файл сценария подписки.")
    raw = path.read_bytes()
    if hashlib.sha256(raw).hexdigest() != ref.removesuffix(".json"):
        raise ValueError("Повреждён файл сценария подписки.")
    return json.loads(raw)


def policies(node):
    if ref := node.get("provider_scenario_ref"):
        payload = _load(ref)
        return payload["model"], payload.get("edits", {})
    return node.get("provider_profile"), node.get("provider_scenario", {})


def source_policy(profile):
    if ref := profile.get("source_policy_ref"):
        return _load(ref)["source"]
    return profile.get("source_policy", {})


def materialize_node(node):
    """Expand a single node for a scenario edit or a changed provider model."""
    if "provider_scenario_ref" not in node:
        return
    model, edits = policies(node)
    node["provider_profile"] = model
    if edits:
        node["provider_scenario"] = edits
    else:
        node.pop("provider_scenario", None)
    for key in ("provider_scenario_ref", "provider_model_revision", "provider_default_route"):
        node.pop(key, None)


def model_revision(node):
    if revision := node.get("provider_model_revision"):
        return revision
    if model := node.get("provider_profile"):
        return _fingerprint(model)
    return None


def replace_model(node, model):
    if node.get("provider_scenario_ref") and model_revision(node) == _fingerprint(model):
        return
    materialize_node(node)
    node["provider_profile"] = model


def _compact_node(node, directory):
    model = node.get("provider_profile")
    if not model or node.get("provider_scenario_ref"):
        return node
    from vpn_provider_scenario import baseline_fallback

    edits = node.get("provider_scenario", {})
    payload = {"channel": node["proxy"]["name"], "model": model, "edits": edits}
    compact = {key: value for key, value in node.items() if key != "provider_scenario"}
    compact["provider_scenario_ref"] = _store(directory, payload)
    compact["provider_model_revision"] = _fingerprint(model)
    compact["provider_default_route"] = baseline_fallback(model)
    compact["provider_profile"] = {key: model[key] for key in TRANSPORT if key in model}
    if not compact["provider_profile"]:
        compact["provider_profile"] = {"stored": True}
    summary = {key: edits[key] for key in ("name", "fallback") if key in edits}
    if summary:
        compact["provider_scenario"] = summary
    return compact


def _compact_subscription(subscription, directory):
    if not (profiles := subscription.get("provider_profiles")):
        return subscription
    items = []
    for profile in profiles:
        if profile.get("source_policy") is not None:
            compact = dict(profile)
            compact["source_policy_ref"] = _store(directory, {"source": compact.pop("source_policy")})
            items.append(compact)
        else:
            items.append(profile)
    return {**subscription, "provider_profiles": items}


def compact(db, root):
    directory = Path(root) / DIRECTORY
    result = {**db, "nodes": [_compact_node(node, directory) for node in db["nodes"]]}
    if "subscriptions" in db:
        result["subscriptions"] = {sid: _compact_subscription(sub, directory)
                                   for sid, sub in db["subscriptions"].items()}
    return result


def references(db):
    result = {node["provider_scenario_ref"] for node in db.get("nodes", ()) if "provider_scenario_ref" in node}
    result.update(profile["source_policy_ref"] for sub in db.get("subscriptions", {}).values()
                  for profile in sub.get("provider_profiles", ()) if "source_policy_ref" in profile)
    if any(not isinstance(ref, str) or not FILENAME.fullmatch(ref) for ref in result):
        raise ValueError("Недопустимый файл сценария подписки.")
    return result


def remove_unreferenced(db, root):
    """Run after boot recovery, before constructing views of managed proxies."""
    directory = Path(root) / DIRECTORY
    if not directory.is_dir() or directory.is_symlink():
        return
    saved = references(db)
    removed = False
    for path in directory.iterdir():
        if FILENAME.fullmatch(path.name) and path.name not in saved and path.is_file() and not path.is_symlink():
            path.unlink()
            removed = True
    if removed:
        sync_dir(directory)
