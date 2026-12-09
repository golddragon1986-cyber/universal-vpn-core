#!/usr/bin/env python3
import json
import fcntl
import os
import re
import shutil
import tempfile
import time
from urllib.request import Request, urlopen

from durable_io import replace as durable_replace

TEMPLATE = "/etc/mihomo/rules/panel-managed-template.yaml"
CANDIDATE = "/etc/mihomo/default_config_candidate.yaml"
LAST_GOOD = CANDIDATE + ".last-good"
API = "http://127.0.0.1:9090"
SETTINGS = "/etc/mihomo/rules/routing-settings.json"

RULE_BEGIN = "# BEGIN SERVICE-ROUTES"
RULE_END = "# END SERVICE-ROUTES"
GROUP_BEGIN = "# BEGIN SERVICE-CHANNEL-GROUPS"
GROUP_END = "# END SERVICE-CHANNEL-GROUPS"
FAKE_BEGIN = "# BEGIN SERVICE-FAKE-IP"
FAKE_END = "# END SERVICE-FAKE-IP"
SELECTOR_BEGIN = "# BEGIN SELECTOR-CHANNELS"
SELECTOR_END = "# END SELECTOR-CHANNELS"
BALANCE_BEGIN = "# BEGIN BALANCE-CHANNELS"
BALANCE_END = "# END BALANCE-CHANNELS"
DNS_MODE_RE = re.compile(r"(?m)^([ \t]*enhanced-mode:[ \t]*)([^#\s]+)(.*)$")

def get_block(text, begin, end):
    pattern = re.compile(
        r"(?m)^[ \t]*" + re.escape(begin) +
        r"[ \t]*\n.*?^[ \t]*" + re.escape(end) + r"[ \t]*$",
        re.S
    )
    matches = list(pattern.finditer(text))
    if len(matches) != 1:
        raise RuntimeError("Expected exactly one marked block: " + begin)
    return matches[0].group(0)

def replace_block(base, new_block, begin, end):
    pattern = re.compile(
        r"(?m)^[ \t]*" + re.escape(begin) +
        r"[ \t]*\n.*?^[ \t]*" + re.escape(end) + r"[ \t]*$",
        re.S
    )
    result, count = pattern.subn(lambda _: new_block, base)
    if count != 1:
        raise RuntimeError("Could not replace exactly one marked block: " + begin)
    return result

def domain_suffix_routes(block):
    pattern = r"""(?m)^[ \t]*-[ \t]*["']?DOMAIN-SUFFIX,([^,\s"']+),([^,\s"']+)"""
    return {(match[1].lower(), match[2]) for match in re.finditer(pattern, block)}


def domains_in(block):
    return {domain for domain, _ in domain_suffix_routes(block)}

def dns_mode(text):
    matches = list(DNS_MODE_RE.finditer(text))
    if len(matches) != 1:
        raise RuntimeError("Expected one DNS enhanced-mode setting")
    return matches[0].group(2)


def compose(template, settings):
    """Build the runtime YAML from the managed template for boot and reload."""
    from client_policy import compose as compose_clients
    from dns_panel import apply_settings
    from log_panel import saved_level
    from network_priority import apply as apply_network_priority
    from quick_scenarios import compose as compose_scenario
    from router_routes import with_service_tun_routes

    template = apply_settings(template)
    text = template
    for begin, end in ((RULE_BEGIN, RULE_END), (GROUP_BEGIN, GROUP_END), (FAKE_BEGIN, FAKE_END),
                       (SELECTOR_BEGIN, SELECTOR_END), (BALANCE_BEGIN, BALANCE_END)):
        get_block(text, begin, end)
    if not settings.get("services_enabled", True):
        from geodata_service_files import with_providers, with_reject_dns

        text = with_reject_dns(with_providers(text))
        text = replace_block(text, f"  {RULE_BEGIN}\n  {RULE_END}", RULE_BEGIN, RULE_END)
        text = replace_block(text, f"    {FAKE_BEGIN}\n    {FAKE_END}", FAKE_BEGIN, FAKE_END)
    if level := saved_level():
        text = re.sub(r"^log-level:.*$", "log-level: " + level, text, flags=re.M)
    text = compose_scenario(apply_network_priority(text), settings)
    text = with_service_tun_routes(text, template)
    return compose_clients(text), dns_mode(text)


def managed_domains(text):
    from provider_priority import BEGIN as PROFILE_RULE_BEGIN, END as PROFILE_RULE_END

    profile = text.partition(PROFILE_RULE_BEGIN)[2].partition(PROFILE_RULE_END)[0]
    return domains_in(get_block(text, RULE_BEGIN, RULE_END)) | domains_in(profile)


def write_routing_settings(settings):
    directory = os.path.dirname(SETTINGS)
    fd, temp_path = tempfile.mkstemp(prefix=".routing-settings-", dir=directory)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump(settings, f, ensure_ascii=False, indent=2)
            f.write("\n")
            f.flush()
            os.fsync(f.fileno())
        durable_replace(temp_path, SETTINGS)
    finally:
        if os.path.exists(temp_path):
            os.unlink(temp_path)


def api_json(path):
    with urlopen(API + path, timeout=8) as response:
        return json.loads(response.read().decode("utf-8"))

def put_config():
    body = json.dumps({"path": CANDIDATE}).encode("utf-8")
    req = Request(
        API + "/configs?force=true",
        data=body,
        headers={"Content-Type": "application/json"},
        method="PUT",
    )
    # Rebuilding a large ruleset can take longer than the previous fixed
    # deadline; wait for the controller's definite success or failure.
    with urlopen(req, timeout=60) as response:
        status=response.status
    from log_panel import restore_level
    restore_level()
    from client_policy import runtime as client_runtime
    client_runtime()
    return status

def verify(check_domains):
    rules = api_json("/rules").get("rules", [])
    actual = set()
    for rule in rules:
        typ = str(rule.get("type", "")).lower()
        payload = str(rule.get("payload", "")).lower()
        proxy = str(rule.get("proxy", ""))
        if typ in ("domainsuffix", "domain-suffix") and payload in check_domains:
            actual.add((payload, proxy))

    text = open(CANDIDATE, encoding="utf-8").read()
    from provider_priority import RULES
    section = RULES.search(text)
    if section is None:
        raise RuntimeError("The candidate has no routing rules section")
    expected = {(domain, target) for domain, target in domain_suffix_routes(section["body"])
                if domain in check_domains}

    if actual != expected:
        raise RuntimeError(
            "Active rules differ from candidate; "
            f"expected={sorted(expected)!r}, actual={sorted(actual)!r}"
        )
    return len(expected)


def save_last_good():
    directory = os.path.dirname(CANDIDATE)
    fd, temp_path = tempfile.mkstemp(prefix=".last-good-", dir=directory)
    try:
        with open(CANDIDATE, "rb") as source, os.fdopen(fd, "wb") as target:
            shutil.copyfileobj(source, target)
            target.flush()
            os.fsync(target.fileno())
        durable_replace(temp_path, LAST_GOOD)
    finally:
        if os.path.exists(temp_path):
            os.unlink(temp_path)
    # Remove only dated automatic copies created by this apply script.
    pattern = re.compile(re.escape(os.path.basename(CANDIDATE)) + r"\.apply-backup-\d{8}-\d{6}$")
    for entry in os.scandir(directory):
        if pattern.fullmatch(entry.name) and entry.is_file(follow_symlinks=False):
            os.unlink(entry.path)

def main():
    with open(CANDIDATE, encoding="utf-8") as f:
        old_text = f.read()
    with open(TEMPLATE, encoding="utf-8") as f:
        template_text = f.read()

    routing_settings = {}
    if os.path.isfile(SETTINGS):
        with open(SETTINGS, encoding="utf-8") as f:
            routing_settings = json.load(f)
        if not isinstance(routing_settings, dict):
            raise RuntimeError("Invalid routing-settings.json")
    original_settings = dict(routing_settings)
    try:
        main_route = api_json("/proxies/SELECTOR").get("now")
    except Exception:
        main_route = None
    routing_settings.pop("dns_enhanced_mode_before_direct", None)
    new_text, target_dns_mode = compose(template_text, routing_settings)
    check_domains = managed_domains(old_text) | managed_domains(new_text)
    from router_routes import service_networks, sync_service_routes
    old_networks = service_networks(old_text)
    new_networks = service_networks(new_text)
    routes_synced = False
    transit_snapshot = None
    settings_written = False
    from transit_mode import active as transit_active, active_port_matches
    capture_desired = transit_active()
    ingress_desired = capture_desired or bool(active_port_matches())

    directory = os.path.dirname(CANDIDATE)
    rollback_fd, backup = tempfile.mkstemp(prefix=".apply-rollback-", dir=directory)
    os.close(rollback_fd)
    shutil.copy2(CANDIDATE, backup)
    fd, temp_path = tempfile.mkstemp(
        prefix=".service-routes-", dir=directory
    )
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            f.write(new_text)
            f.flush()
            os.fsync(f.fileno())
        durable_replace(temp_path, CANDIDATE)

        # The controller parses the candidate before applying it.
        put_config()
        verified = verify(check_domains)
        from client_policy import sync_transit
        if ingress_desired:
            transit_snapshot = sync_transit()
        if old_networks != new_networks or capture_desired:
            sync_service_routes(new_networks)
            routes_synced = True
        if routing_settings != original_settings:
            write_routing_settings(routing_settings)
            settings_written = True
        if not ingress_desired:
            transit_snapshot = sync_transit()
        if new_text != old_text:
            for cache_path in ("/cache/fakeip/flush", "/cache/dns/flush"):
                try:
                    request = Request(API + cache_path, data=b"", method="POST")
                    with urlopen(request, timeout=10):
                        pass
                except Exception as cache_error:
                    print("WARNING: could not flush " + cache_path + ": " + str(cache_error))
        try:
            save_last_good()
        except Exception as backup_error:
            print("WARNING: could not update last successful configuration:", backup_error)
        print(
            f"OK: applied {verified} service rules and channel groups; "
            f"main route={main_route}; DNS mode={target_dns_mode}; "
            f"backup: {LAST_GOOD}"
        )

    except Exception:
        if settings_written:
            if original_settings:
                write_routing_settings(original_settings)
            else:
                os.unlink(SETTINGS)
        if transit_snapshot is not None:
            try:
                from client_policy import restore as restore_transit
                from router_routes import Router
                restore_transit(Router(), transit_snapshot)
            except Exception as rollback_error:
                print("WARNING: TRANSIT policy rollback failed:", rollback_error)
        shutil.copy2(backup, CANDIDATE)
        if routes_synced:
            try:
                sync_service_routes(old_networks)
            except Exception as rollback_error:
                print("WARNING: RouterOS route rollback failed:", rollback_error)
        try:
            put_config()
        except Exception as rollback_error:
            print("WARNING: runtime rollback failed:", rollback_error)
        raise
    finally:
        if os.path.exists(temp_path):
            os.unlink(temp_path)
        if os.path.exists(backup):
            os.unlink(backup)

if __name__ == "__main__":
    with open(CANDIDATE + ".apply.lock", "a") as apply_lock:
        fcntl.flock(apply_lock, fcntl.LOCK_EX)
        main()
