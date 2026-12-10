"""Extract native Mihomo connections from a subscription document."""

import base64
import hashlib
import ipaddress
import json
import re
import sys
import tempfile
from functools import cache
from pathlib import Path

PROXIES_LINE = re.compile(r"""(?m)^[ \t]*(?:proxies|"proxies"|'proxies')[ \t]*:""")
YAML_STRING = "tag:yaml.org,2002:str"
SUBSCRIPTION_TYPES = {
    "vless", "vmess", "ss", "ssr", "trojan", "socks5", "http",
    "hysteria", "hysteria2", "tuic", "anytls", "snell", "mieru",
}
# The core may treat these fields as a path, including inside plugins.
FILE_OPTIONS = {"certificate", "private-key", "ca", "ca-file"}


def looks_like_yaml(text):
    return bool(PROXIES_LINE.search(text)) or text.lstrip().startswith("{")


def bundled_yaml_archive():
    package = Path(__file__).with_name("pyyaml-6.0.4.json")
    data = json.loads(package.read_bytes())
    raw = base64.b64decode(data["archive"], validate=True)
    digest = hashlib.sha256(raw).hexdigest()
    if digest != data["sha256"]:
        raise ValueError("Invalid bundled PyYAML archive")

    cache_dir = package.parent / "__pycache__"
    cache_dir.mkdir(mode=0o700, exist_ok=True)
    archive = cache_dir / f"{package.stem}-{digest[:16]}.pyz"
    if archive.is_file() and archive.read_bytes() == raw:
        return archive
    with tempfile.TemporaryDirectory(prefix=".pyyaml-", dir=cache_dir) as folder:
        temporary = Path(folder) / archive.name
        temporary.write_bytes(raw)
        temporary.replace(archive)
    return archive


@cache
def yaml_loader():
    archive = str(bundled_yaml_archive())
    sys.path.insert(0, archive)
    try:
        import yaml
    finally:
        sys.path.remove(archive)

    class SubscriptionLoader(yaml.SafeLoader):
        # Bound composition before constructing any objects. Aliases could
        # expand a small subscription into a large proxy configuration.
        depth = 0
        nodes = 0

        def compose_node(self, parent, index):
            self.nodes += 1
            if self.nodes > 30000 or self.depth >= 32 or self.check_event(yaml.AliasEvent):
                raise ValueError("Invalid subscription YAML structure")
            self.depth += 1
            try:
                return super().compose_node(parent, index)
            finally:
                self.depth -= 1

        def construct_mapping(self, node, deep=False):
            if not isinstance(node, yaml.MappingNode):
                return super().construct_mapping(node, deep)
            values = {}
            for key, value in node.value:
                if key.tag != YAML_STRING or key.value in values or key.value in FILE_OPTIONS:
                    raise ValueError("Invalid or duplicate subscription YAML key")
                values[key.value] = self.construct_object(value, deep=deep)
            return values

    # Mihomo's YAML decoder uses true/false as booleans in generic maps.
    # Preserve plain values such as "on" in names or credentials.
    SubscriptionLoader.yaml_implicit_resolvers = {
        first: [(tag, pattern) for tag, pattern in rules
                if tag not in {"tag:yaml.org,2002:bool", "tag:yaml.org,2002:timestamp"}]
        for first, rules in yaml.SafeLoader.yaml_implicit_resolvers.items()
    }
    SubscriptionLoader.add_implicit_resolver(
        "tag:yaml.org,2002:bool", re.compile(r"^(?:true|false|True|False|TRUE|FALSE)$"), "tTfF"
    )
    return yaml, SubscriptionLoader


def extract_proxies(text, max_nodes):
    yaml, loader_type = yaml_loader()
    try:
        loader = loader_type(text)
        try:
            document = loader.get_single_node()
            if not isinstance(document, yaml.MappingNode):
                raise ValueError("Expected a subscription mapping")
            proxies = [value for key, value in document.value
                       if key.tag == YAML_STRING and key.value == "proxies"]
            if (len(proxies) != 1 or not isinstance(proxies[0], yaml.SequenceNode)
                    or not 1 <= len(proxies[0].value) <= max_nodes):
                raise ValueError("Expected one bounded list of proxies")
            return loader.construct_document(proxies[0])
        finally:
            loader.dispose()
    except yaml.YAMLError:
        raise ValueError("Invalid subscription YAML") from None


def normalize_proxy(node):
    if (not isinstance(node, dict) or node.get("type") not in SUBSCRIPTION_TYPES
            or not isinstance(node.get("name"), str) or not node["name"].strip()
            or not isinstance(node.get("server"), str) or not node["server"].strip()):
        raise ValueError("Invalid Mihomo proxy")
    try:
        address = ipaddress.ip_address(node["server"].strip().removeprefix("[").removesuffix("]"))
    except ValueError:
        address = None
    # Providers sometimes put an informational entry at 0.0.0.0:1 in an
    # otherwise working feed. It cannot be used as a connection.
    if address is not None and address.is_unspecified:
        return None
    port = node.get("port")
    if isinstance(port, str) and re.fullmatch(r"[0-9]{1,5}", port):
        port = int(port)
    if type(port) is not int or not 1 <= port <= 65535 or node.get("dialer-proxy"):
        raise ValueError("Invalid port or external proxy dependency")
    normalized = {**node, "port": port}
    # The existing subscription store and Mihomo provider writer use JSON.
    json.dumps(normalized, allow_nan=False)
    return normalized


def parse_mihomo_yaml(text, *, max_nodes, skipped=None):
    result = []
    for index, node in enumerate(extract_proxies(text, max_nodes), 1):
        try:
            normalized = normalize_proxy(node)
        except (TypeError, ValueError):
            if skipped is None:
                raise
            skipped.append(index)
            continue
        if normalized is not None:
            result.append(normalized)
    return result
