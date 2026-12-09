"""Extract reusable metadata from an open Happ subscription response."""

import base64
import json
import re
from urllib.parse import unquote, urlsplit


_BASE64 = re.compile(r"[A-Za-z0-9+/\-_]+={0,2}")
_COMMENT_FIELD = re.compile(r"#([a-z][a-z0-9-]*)(?:[ \t]*:[ \t]*|[ \t]+)(.*)", re.IGNORECASE)
_ROUTING_PREFIX = "happ://routing/"
_MAX_ROUTING_LINK = 64 * 1024


def _decode64(value):
    if not _BASE64.fullmatch(value):
        return None
    try:
        return base64.b64decode(value + "=" * (-len(value) % 4), altchars=b"-_", validate=True).decode("utf-8-sig")
    except ValueError:
        return None


def _printable(value):
    return bool(value) and not any(ord(char) < 32 or ord(char) == 127 for char in value)


def _label(value, limit):
    if value.lower().startswith("base64:"):
        value = _decode64(value[7:]) or ""
    elif value.endswith("=") or len(value) > limit:
        # A plain short word can also match the Base64 alphabet.
        decoded = _decode64(value)
        if decoded and _printable(decoded):
            value = decoded
    value = value.strip()
    return value[:limit] if _printable(value) else None


def _link(value):
    if len(value) > 2048 or any(char.isspace() for char in value):
        return None
    try:
        url = urlsplit(value)
        port = url.port
        if url.scheme == "https" and url.hostname and url.username is None and (port is None or port > 0):
            return value
    except ValueError:
        pass
    return None


def _unique_json_object(items):
    result = dict(items)
    if len(result) != len(items):
        raise ValueError("Duplicate routing profile fields")
    return result


def _routing(value):
    if len(value) > _MAX_ROUTING_LINK or not value.lower().startswith(_ROUTING_PREFIX):
        return None
    action, _, encoded = value[len(_ROUTING_PREFIX):].partition("/")
    action = action.lower()
    if action == "off" and not encoded:
        return {"action": action}
    if action not in ("add", "onadd"):
        return None
    try:
        source = _decode64(unquote(encoded))
        profile = json.loads(source, object_pairs_hook=_unique_json_object) if source else None
        # Preserve the bounded object for validation by the routing compiler.
        # Reject non-finite numeric values, including overflows such as 1e309.
        json.dumps(profile, allow_nan=False)
    except (ValueError, RecursionError):
        return None
    if isinstance(profile, dict):
        return {"action": action, "profile": profile}
    return None


def _value(key, value):
    if not isinstance(value, str) or not _printable(value := value.strip()):
        return None
    if key == "profile-title":
        return _label(value, 25) if len(value) <= 1024 else None
    if key == "announce":
        return _label(value, 200) if len(value) <= 2048 else None
    if key == "profile-update-interval" and re.fullmatch(r"[0-9]{1,9}", value):
        return int(value)
    if key in ("support-url", "profile-web-page-url", "announce-url"):
        return _link(value)
    if key == "providerid" and re.fullmatch(r"[A-Za-z0-9_-]{1,128}", value):
        return value
    if key == "subscription-userinfo" and len(value) <= 1024:
        return value
    if key == "routing-enable":
        return {"false": False, "0": False, "true": True, "1": True}.get(value.lower())
    if key == "routing":
        return _routing(value)
    return None


def parse_envelope(text, headers=None):
    """Return import text and metadata. Valid response headers take precedence."""
    text = text.lstrip("\ufeff").strip()
    if text and _BASE64.fullmatch(compact := "".join(text.split())):
        decoded = _decode64(compact)
        if decoded and (decoded.lstrip().startswith(("{", "[", "#")) or "://" in decoded):
            text = decoded.strip()

    clean, metadata = [], {}
    for line in text.splitlines(keepends=True):
        content = line.rstrip("\r\n")
        if content.startswith("#"):
            field = _COMMENT_FIELD.fullmatch(content)
            if field and (value := _value(key := field[1].lower(), field[2])) is not None:
                metadata[key] = value
        elif content.lower().startswith(_ROUTING_PREFIX):
            if (value := _routing(content.rstrip())) is not None:
                metadata["routing"] = value
        else:
            clean.append(line)
    for name, raw in headers.items() if headers is not None else ():
        key = name.lower()
        if (value := _value(key, raw)) is not None:
            metadata[key] = value
    return "".join(clean).strip(), metadata
